mod backup;
mod restore;

use crate::adb::binary_shell::{self, ShellInput, ShellOutput};
use crate::adb::{Adb, Device, DeviceState, RootChecks};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const BUFFER: usize = 256 * 1024;
const IDLE_LIMIT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    Auto,
    Tar,
    Direct,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Tar => "TAR stream",
            Self::Direct => "Direct ADB",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Conflict {
    #[default]
    Stop,
    Replace,
    Resume,
}

impl Conflict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stop => "Stop on conflict",
            Self::Replace => "Replace existing files",
            Self::Resume => "Resume matching files",
        }
    }
}

pub enum Job {
    Backup {
        root: bool,
        selection: Vec<String>,
        destination: PathBuf,
        verify_source: bool,
        resume: bool,
        estimate: Option<u64>,
    },
    Restore {
        source: PathBuf,
        selection: Vec<PathBuf>,
        destination: String,
        conflict: Conflict,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub stage: &'static str,
    pub bytes: u64,
    pub total: Option<u64>,
    pub bytes_per_second: f64,
}

pub struct Transfer<'a> {
    pub adb: Adb,
    pub device: Device,
    pub cancelled: &'a AtomicBool,
    notify: &'a mut dyn FnMut(Progress),
    phase: &'static str,
    bytes: u64,
    total: Option<u64>,
    started: Instant,
    updated: Instant,
}

impl<'a> Transfer<'a> {
    pub fn execute(
        device: Device,
        job: Job,
        method: Method,
        cancelled: &'a AtomicBool,
        notify: &'a mut dyn FnMut(Progress),
    ) -> io::Result<String> {
        let mut transfer = Self {
            adb: Adb::discover()?,
            device,
            cancelled,
            notify,
            phase: "Checking device",
            bytes: 0,
            total: None,
            started: Instant::now(),
            updated: Instant::now(),
        };
        transfer.phase("Checking device", None);
        let device = transfer
            .adb
            .devices()?
            .into_iter()
            .find(|device| device.serial == transfer.device.serial)
            .ok_or_else(|| denied("The selected device disconnected."))?;
        if device.state != DeviceState::Authorized || device.transport != transfer.device.transport
        {
            return Err(denied(
                "The device authorization or transport changed. Refresh and retry.",
            ));
        }
        transfer.device = device;
        match job {
            Job::Backup {
                root,
                selection,
                destination,
                verify_source,
                resume,
                estimate,
            } => {
                if root {
                    let caps = transfer
                        .adb
                        .probe(&transfer.device, &mut RootChecks::default())?;
                    if !caps.private || !caps.tar {
                        return Err(denied(
                            "Root/TAR or direct rooted storage is no longer available.",
                        ));
                    }
                }
                backup::run(
                    &mut transfer,
                    backup::Options {
                        root,
                        selection: &selection,
                        destination: &destination,
                        requested: method,
                        verify_source,
                        resume,
                        estimate,
                    },
                )
            }
            Job::Restore {
                source,
                selection,
                destination,
                conflict,
            } => restore::run(
                &mut transfer,
                &source,
                &selection,
                &destination,
                method,
                conflict,
            ),
        }
    }

    fn phase(&mut self, phase: &'static str, total: Option<u64>) {
        self.phase = phase;
        self.bytes = 0;
        self.total = total;
        self.started = Instant::now();
        self.emit();
    }

    fn advance(&mut self, bytes: usize) {
        self.bytes += bytes as u64;
        if self.updated.elapsed() >= Duration::from_millis(250) {
            self.emit();
        }
    }

    fn emit(&mut self) {
        self.updated = Instant::now();
        (self.notify)(Progress {
            stage: self.phase,
            bytes: self.bytes,
            total: self.total,
            bytes_per_second: self.bytes as f64 / self.started.elapsed().as_secs_f64().max(0.001),
        });
    }

    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Transfer cancelled.",
            ));
        }
        Ok(())
    }

    fn command<T>(
        &mut self,
        args: &[&str],
        input: bool,
        run: impl FnOnce(
            &mut Self,
            Option<ChildStdin>,
            &mut ChildStdout,
            &AtomicU64,
            Instant,
        ) -> io::Result<T>,
    ) -> io::Result<T> {
        self.check()?;
        let mut args_for_device = vec!["-s", self.device.serial.as_str()];
        if let Some(transport) = self.device.transport.as_deref() {
            args_for_device.extend(["-t", transport]);
        }
        args_for_device.extend_from_slice(args);
        let mut child = self
            .adb
            .command(&args_for_device)
            .stdin(if input { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let mut stdout = child.stdout.take().expect("ADB stdout pipe");
        let stderr = child.stderr.take().expect("ADB stderr pipe");
        let cancelled = self.cancelled;
        let start = Instant::now();
        let idle_limit = if matches!(args.first().copied(), Some("push" | "pull")) {
            Duration::from_secs(2 * 60 * 60)
        } else {
            IDLE_LIMIT
        };
        let activity = AtomicU64::new(0);
        thread::scope(|threads| {
            let (finished, signal) = mpsc::channel();
            let activity = &activity;
            let watchdog = threads.spawn(move || {
                loop {
                    if let Some(status) = child.try_wait()? {
                        return Ok(status);
                    }
                    let last = activity.load(Ordering::Relaxed);
                    let stopping = cancelled.load(Ordering::Relaxed)
                        || last == u64::MAX
                        || start.elapsed().as_millis() as u64
                            > last.saturating_add(idle_limit.as_millis() as u64);
                    if stopping
                        || !matches!(
                            signal.recv_timeout(Duration::from_millis(100)),
                            Err(RecvTimeoutError::Timeout) | Ok(true)
                        )
                    {
                        let _ = child.kill();
                        return child.wait();
                    }
                }
            });
            let messages = threads.spawn(move || read_messages(stderr));
            let result = run(self, stdin, &mut stdout, activity, start);
            drop(stdout);
            if result.is_err() {
                let _ = finished.send(false);
            }
            let status = watchdog.join().expect("ADB process monitor")?;
            let message = messages.join().expect("ADB error reader")?;
            self.check()?;
            if let Err(error) = &result
                && !matches!(
                    error.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof
                )
            {
                return result;
            }
            if !status.success() {
                return Err(io::Error::other(if message.trim().is_empty() {
                    "ADB lost the transfer or the remote operation failed. Check the device and available storage.".into()
                } else {
                    message.trim().to_string()
                }));
            }
            result
        })
    }

    fn shell(&mut self, script: &str) -> io::Result<Vec<u8>> {
        self.command(&["shell", "-T", script], false, |_, _, output, _, _| {
            let mut bytes = Vec::new();
            output.take(128 * 1024 + 1).read_to_end(&mut bytes)?;
            if bytes.len() > 128 * 1024 {
                return Err(invalid("Unexpectedly large reply from the device."));
            }
            Ok(bytes)
        })
    }

    fn binary_shell<T>(
        &mut self,
        script: &str,
        input: bool,
        consume: impl FnOnce(&mut Self, Option<ShellInput<'a>>, &mut ShellOutput<'a>) -> io::Result<T>,
    ) -> io::Result<T> {
        self.check()?;
        let (mut output, stdin) =
            binary_shell::connect(&self.device, script, self.cancelled, IDLE_LIMIT)?;
        let stdin = if input {
            Some(stdin)
        } else {
            stdin.close()?;
            None
        };
        let result = consume(self, stdin, &mut output);
        self.check()?;
        let result = result?;
        io::copy(&mut output, &mut io::sink())?;
        Ok(result)
    }

    fn sync_file(&mut self, args: &[&str], total: u64) -> io::Result<()> {
        self.command(args, false, |state, _, output, activity, started| {
            let mut chunk = [0; 4096];
            let mut prefix = Vec::with_capacity(16);
            loop {
                state.check()?;
                let count = output.read(&mut chunk)?;
                if count == 0 {
                    return Ok(());
                }
                note(activity, started);
                for byte in &chunk[..count] {
                    if matches!(*byte, b'\r' | b'\n') {
                        if let Some(percent) = sync_percent(&prefix) {
                            let done = total.saturating_mul(u64::from(percent)) / 100;
                            state.advance(done.saturating_sub(state.bytes) as usize);
                        }
                        prefix.clear();
                    } else if prefix.len() < 16 {
                        prefix.push(*byte);
                    }
                }
            }
        })?;
        self.advance(total.saturating_sub(self.bytes) as usize);
        Ok(())
    }
}

fn sync_percent(prefix: &[u8]) -> Option<u8> {
    let progress = std::str::from_utf8(prefix).ok()?.strip_prefix('[')?;
    let (percent, _) = progress.split_once("%]")?;
    percent
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|value| *value <= 100)
}

fn read_messages(mut input: impl Read) -> io::Result<String> {
    let mut bytes = Vec::new();
    (&mut input).take(8192).read_to_end(&mut bytes)?;
    io::copy(&mut input, &mut io::sink())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn note(activity: &AtomicU64, start: Instant) {
    activity.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
}

fn hash_copy(
    input: &mut impl Read,
    output: &mut impl Write,
    buffer: &mut [u8],
    mut advance: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut size = 0;
    loop {
        advance(0)?;
        let read = input.read(buffer)?;
        if read == 0 {
            return Ok((size, format!("{:x}", hasher.finalize())));
        }
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        size += read as u64;
        advance(read)?;
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn denied(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}

fn relative(path: &str) -> io::Result<&str> {
    if path.is_empty()
        || path
            .split('/')
            .any(|part| matches!(part, "" | "." | "..") || part.contains('\0'))
    {
        return Err(invalid(
            "A file path is empty, absolute or traverses its directory.",
        ));
    }
    Ok(path)
}

fn remote_child<'a>(base: &str, path: &'a str) -> io::Result<&'a str> {
    path.strip_prefix(base)
        .and_then(|suffix| suffix.strip_prefix('/'))
        .ok_or_else(|| invalid("The selected item is outside the selected storage root."))
        .and_then(relative)
}

fn belongs(path: &str, parent: &str) -> bool {
    path == parent
        || path
            .strip_prefix(parent)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn direct_candidate(path: &str, bytes: u64) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, ext)| ext);
    bytes >= 64 * 1024 * 1024
        && [
            "zip", "gz", "xz", "zst", "7z", "img", "rar", "apk", "mp4", "mkv", "tar",
        ]
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_have_component_boundaries() {
        for unsafe_path in ["", "/etc/hosts", "a//b", "a/../b", "./a", "a\0b"] {
            assert!(relative(unsafe_path).is_err());
        }
        assert_eq!(
            remote_child("/storage/emulated/0", "/storage/emulated/0/照片").unwrap(),
            "照片"
        );
        assert!(!belongs("photo-extra/a", "photo"));
    }

    #[test]
    fn streaming_digest_is_independent_of_buffer_boundaries() {
        let mut output = Vec::new();
        let (length, digest) =
            hash_copy(&mut &b"abc"[..], &mut output, &mut [0; 2], |_| Ok(())).unwrap();
        assert_eq!(length, 3);
        assert_eq!(output, b"abc");
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn measures_equivalent_streaming_buffer_sizes() {
        let fixture = vec![0x5a; 8 * 1024 * 1024];
        let expected = format!("{:x}", Sha256::digest(&fixture));
        for kib in [64, 256, 1024] {
            let mut buffer = vec![0; kib * 1024];
            let mut samples = [Duration::ZERO; 3];
            for sample in &mut samples {
                let started = Instant::now();
                let (bytes, hash) = hash_copy(
                    &mut fixture.as_slice(),
                    &mut io::sink(),
                    &mut buffer,
                    |_| Ok(()),
                )
                .unwrap();
                *sample = started.elapsed();
                assert_eq!(bytes, fixture.len() as u64);
                assert_eq!(hash, expected);
            }
            samples.sort_unstable();
            writeln!(
                io::stdout().lock(),
                "Fenrir synthetic buffer check: {kib} KiB, median {:?} for 8 MiB + SHA-256",
                samples[1]
            )
            .unwrap();
        }
    }

    #[test]
    fn direct_progress_accepts_only_adb_percent_prefixes() {
        assert_eq!(sync_percent(b"[ 25%] file"), Some(25));
        assert_eq!(sync_percent(b"[100%] file"), Some(100));
        assert_eq!(sync_percent(b"[101%] file"), None);
        assert_eq!(sync_percent(b"done [5%]"), None);
    }
}
