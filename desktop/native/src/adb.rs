use crate::browser::Entry;

pub(crate) mod binary_shell;

use std::collections::HashMap;
use std::env;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

pub const SHARED: &str = "/storage/emulated/0";
pub const PRIVATE: &str = "/data/media/0";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const ROOT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceState {
    Authorized,
    Unauthorized,
    Offline,
    Disconnected,
    Other(String),
}

impl DeviceState {
    pub fn label(&self) -> &str {
        match self {
            Self::Authorized => "Authorized",
            Self::Unauthorized => "Unauthorized",
            Self::Offline => "Offline",
            Self::Disconnected => "Disconnected",
            Self::Other(value) => value,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: DeviceState,
    pub model: String,
    pub connection: &'static str,
    pub transport: Option<String>,
}

pub fn parse_devices(line_list: &str) -> Vec<Device> {
    line_list
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?;
            let raw_state = parts.next()?;
            if serial == "List" || serial.starts_with('*') || serial.starts_with('-') {
                return None;
            }
            let state = match raw_state {
                "device" => DeviceState::Authorized,
                "unauthorized" | "authorizing" => DeviceState::Unauthorized,
                "offline" => DeviceState::Offline,
                "no" => DeviceState::Other("USB permissions unavailable".into()),
                value => DeviceState::Other(value.into()),
            };
            let mut model = "Unknown".into();
            let mut transport = None;
            let mut usb = false;
            for part in parts {
                if let Some(value) = part.strip_prefix("model:") {
                    model = value.replace('_', " ");
                } else if let Some(value) = part.strip_prefix("transport_id:") {
                    transport = Some(value.into());
                } else if part.starts_with("usb:") {
                    usb = true;
                }
            }
            let connection = if serial.starts_with("emulator-") {
                "Emulator"
            } else if usb {
                "USB"
            } else if serial.parse::<SocketAddr>().is_ok()
                || serial
                    .trim_end_matches('.')
                    .ends_with("._adb-tls-connect._tcp")
            {
                "Wireless / TCP"
            } else {
                "Unknown"
            };
            Some(Device {
                serial: serial.into(),
                state,
                model,
                connection,
                transport,
            })
        })
        .take(64)
        .collect()
}

// Preserve an explicitly selected device through temporary disconnections.
pub fn keep_selected(devices: &mut Vec<Device>, previous: &[Device], selected: Option<&str>) {
    if let Some(selected) = selected
        && !devices.iter().any(|device| device.serial == selected)
        && let Some(previous) = previous.iter().find(|device| device.serial == selected)
    {
        let mut disconnected = previous.clone();
        disconnected.state = DeviceState::Disconnected;
        disconnected.transport = None;
        devices.push(disconnected);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    Verified,
    Unavailable,
    Denied,
    TimedOut,
    Inconclusive,
}

impl Root {
    fn latched(&self) -> bool {
        matches!(self, Self::Unavailable | Self::Denied | Self::TimedOut)
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Verified => "Verified (uid=0)",
            Self::Unavailable => "Unavailable",
            Self::Denied => "Denied",
            Self::TimedOut => "Authorization timed out",
            Self::Inconclusive => "Unverified",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Capabilities {
    pub model: String,
    pub name: String,
    pub connection: &'static str,
    pub android: String,
    pub root: Root,
    pub shared: bool,
    pub private: bool,
    pub tar: bool,
    pub sizes: bool,
    pub browse: bool,
}

#[derive(Debug)]
pub struct Output {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub struct Adb {
    path: PathBuf,
}

impl Adb {
    pub fn discover() -> io::Result<Self> {
        if let Some(path) = env::var_os("FENRIR_ADB") {
            let path = PathBuf::from(path);
            if path.is_absolute() && path.is_file() {
                return Ok(Self { path });
            }
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "FENRIR_ADB must point to an existing adb.exe using an absolute path.",
            ));
        }
        let binary = if cfg!(windows) { "adb.exe" } else { "adb" };
        let exe = env::current_exe()?;
        let parent = exe.parent().unwrap_or(Path::new("."));
        let bundled = [
            parent.join("platform-tools").join(binary),
            parent.join(binary),
        ];
        let paths = env::var_os("PATH").unwrap_or_default();
        bundled
            .into_iter()
            .chain(env::split_paths(&paths).filter(|path| path.is_absolute()).map(|path| path.join(binary)))
            .find(|path| path.is_file())
            .map(|path| Self { path })
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "ADB was not found. Set FENRIR_ADB, add official Platform Tools to PATH, or place platform-tools beside Fenrir.exe."))
    }

    pub(crate) fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.path);
        command
            .args(args)
            .stdin(Stdio::null())
            .env_remove("ADB_SERVER_SOCKET")
            .env_remove("ANDROID_ADB_SERVER_ADDRESS")
            .env_remove("ANDROID_ADB_SERVER_PORT");
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        command
    }

    pub fn start(&self) -> io::Result<(String, Vec<Device>)> {
        let version = checked(capture(self.command(&["version"]), REQUEST_TIMEOUT)?)?;
        let version = String::from_utf8_lossy(&version);
        let line = version.lines().next().unwrap_or_default();
        if !line.starts_with("Android Debug Bridge version ") {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The configured program did not identify itself as ADB.",
            ));
        }
        Ok((line.into(), self.devices()?))
    }

    pub(crate) fn devices(&self) -> io::Result<Vec<Device>> {
        let bytes = checked(capture(self.command(&["devices", "-l"]), REQUEST_TIMEOUT)?)?;
        Ok(parse_devices(&String::from_utf8_lossy(&bytes)))
    }

    fn shell(&self, serial: &str, command: &str, timeout: Duration) -> io::Result<Output> {
        capture(
            self.command(&["-s", serial, "shell", "-T", command]),
            timeout,
        )
    }

    pub fn probe(&self, device: &Device, roots: &mut RootChecks) -> io::Result<Capabilities> {
        let mut capabilities = probe(device, roots, |args, timeout| {
            capture(self.command(args), timeout)
        })?;
        if capabilities.connection == "Unknown"
            && let Ok(output) = capture(
                self.command(&["-s", &device.serial, "get-devpath"]),
                Duration::from_secs(2),
            )
            && output.success
            && usb_devpath(String::from_utf8_lossy(&output.stdout).trim())
        {
            capabilities.connection = "USB";
        }
        Ok(capabilities)
    }

    pub fn entries(&self, serial: &str, path: &str, root: bool) -> io::Result<Vec<Entry<String>>> {
        let command = folder_command(path, root);
        // exec-out preserves the framing and filenames containing newlines.
        let output = checked(capture(
            self.command(&["-s", serial, "exec-out", &command]),
            REQUEST_TIMEOUT,
        )?)?;
        parse_entries(&output, path)
    }

    pub fn folder_size(
        &self,
        serial: &str,
        path: &str,
        root: bool,
        time: Duration,
    ) -> io::Result<u64> {
        let command = as_user(&format!("du -sk {}", quote(path)), root);
        let bytes = checked(self.shell(serial, &command, time)?)?;
        String::from_utf8_lossy(&bytes)
            .split_whitespace()
            .next()
            .and_then(|size| size.parse::<u64>().ok())
            .and_then(|size| size.checked_mul(1024))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "ADB returned an invalid size.")
            })
    }

    pub fn track(
        &self,
        publish: impl Fn(Option<Vec<Device>>) + Send + 'static,
    ) -> io::Result<Tracker> {
        // Join the existing loopback ADB server without keeping a second adb.exe running.
        let mut reader = connect_tracker(SocketAddr::from(([127, 0, 0, 1], 5037)))?;
        let socket = reader.try_clone()?;
        let live = Arc::new(AtomicBool::new(true));
        let reader_live = live.clone();
        let thread = thread::spawn(move || {
            while let Ok(devices) = read_snapshot(&mut reader) {
                if !reader_live.load(Ordering::Acquire) {
                    return;
                }
                publish(Some(devices));
            }
            if reader_live.swap(false, Ordering::AcqRel) {
                publish(None);
            }
        });
        Ok(Tracker {
            socket,
            live,
            thread: Some(thread),
        })
    }
}

pub struct Tracker {
    socket: TcpStream,
    live: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for Tracker {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
        let _ = self.socket.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn connect_tracker(address: SocketAddr) -> io::Result<TcpStream> {
    const SERVICE: &[u8] = b"host:track-devices-l";
    let timeout = Duration::from_secs(2);
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    write!(stream, "{:04x}", SERVICE.len())?;
    stream.write_all(SERVICE)?;
    let mut status = [0; 4];
    stream.read_exact(&mut status)?;
    if &status != b"OKAY" {
        return Err(io::Error::other(
            "The local ADB server did not accept live device tracking.",
        ));
    }
    stream.set_read_timeout(None)?;
    Ok(stream)
}

fn read_snapshot(input: &mut impl Read) -> io::Result<Vec<Device>> {
    let mut length = [0; 4];
    input.read_exact(&mut length)?;
    let length = std::str::from_utf8(&length)
        .ok()
        .and_then(|value| u16::from_str_radix(value, 16).ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid ADB notification frame.",
            )
        })?;
    let mut body = vec![0; usize::from(length)];
    input.read_exact(&mut body)?;
    Ok(parse_devices(&String::from_utf8_lossy(&body)))
}

#[derive(Default)]
pub struct RootChecks {
    current: HashMap<String, (Option<String>, Root)>,
}

impl RootChecks {
    pub fn observe(&mut self, devices: &[Device]) {
        self.current.retain(|serial, (transport, root)| {
            root.latched()
                || devices.iter().any(|device| {
                    &device.serial == serial
                        && device.state == DeviceState::Authorized
                        && &device.transport == transport
                })
        });
    }

    fn check(
        &mut self,
        device: &Device,
        run: &mut impl FnMut(&[&str], Duration) -> io::Result<Output>,
    ) -> Root {
        if let Some((transport, root)) = self.current.get(&device.serial)
            && (root.latched() || *transport == device.transport)
        {
            return root.clone();
        }

        let result = classify_root(run(
            &["-s", &device.serial, "shell", "-T", "su", "-c", "id"],
            ROOT_TIMEOUT,
        ));
        // Failed attempts are latched per serial until Fenrir is restarted.
        if self.current.len() < 64 || self.current.contains_key(&device.serial) {
            self.current.insert(
                device.serial.clone(),
                (device.transport.clone(), result.clone()),
            );
        }
        result
    }
}

fn classify_root(result: io::Result<Output>) -> Root {
    let output = match result {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::TimedOut => return Root::TimedOut,
        Err(_) => return Root::Inconclusive,
    };
    let id = String::from_utf8_lossy(&output.stdout);
    if output.success
        && id
            .split_whitespace()
            .next()
            .is_some_and(|field| field == "uid=0" || field.starts_with("uid=0("))
    {
        return Root::Verified;
    }
    let error = format!("{id} {}", String::from_utf8_lossy(&output.stderr)).to_ascii_lowercase();
    if error.contains("permission denied")
        || error.contains("not allowed")
        || error.contains("denied")
    {
        Root::Denied
    } else if error.contains("su:")
        && (error.contains("not found") || error.contains("inaccessible"))
    {
        Root::Unavailable
    } else {
        Root::Inconclusive
    }
}

fn probe(
    device: &Device,
    roots: &mut RootChecks,
    mut run: impl FnMut(&[&str], Duration) -> io::Result<Output>,
) -> io::Result<Capabilities> {
    if device.state != DeviceState::Authorized {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Select an authorized device.",
        ));
    }
    let serial = &device.serial;
    let script = concat!(
        "printf 'model=%s\\nandroid=%s\\nmarket=%s\\n' \"$(getprop ro.product.model)\" \"$(getprop ro.build.version.release)\" \"$(getprop ro.product.marketname)\"; ",
        "if [ -d /storage/emulated/0 ] && [ -r /storage/emulated/0 ] && [ -x /storage/emulated/0 ]; then echo shared=1; fi; ",
        "if command -v tar >/dev/null 2>&1 && tar --help >/dev/null 2>&1; then echo tar=1; fi; ",
        "if find . -maxdepth 0 -print0 >/dev/null 2>&1; then echo browse=1; fi; ",
        "if command -v du >/dev/null 2>&1; then echo sizes=1; fi"
    );
    let data = checked(run(
        &["-s", serial, "shell", "-T", script],
        REQUEST_TIMEOUT,
    )?)?;
    let data = String::from_utf8_lossy(&data);
    let prop = |key: &str| {
        data.lines().find_map(|line| {
            let (field, value) = line.split_once('=')?;
            (key == field && !value.is_empty()).then_some(value)
        })
    };
    let root = roots.check(device, &mut run);
    let private = root == Root::Verified
        && run(
            &[
                "-s",
                serial,
                "shell",
                "-T",
                "su -c '[ -d /data/media/0 ] && [ -r /data/media/0 ] && [ -x /data/media/0 ]'",
            ],
            REQUEST_TIMEOUT,
        )
        .is_ok_and(|output| output.success);
    let model = prop("model").unwrap_or(&device.model);
    Ok(Capabilities {
        model: model.into(),
        name: friendly_model(model, prop("market")).into(),
        connection: device.connection,
        android: prop("android").unwrap_or("Unknown").into(),
        root,
        shared: prop("shared") == Some("1"),
        private,
        tar: prop("tar") == Some("1"),
        sizes: prop("sizes") == Some("1"),
        browse: prop("browse") == Some("1"),
    })
}

pub(crate) fn quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

pub(crate) fn as_user(command: &str, root: bool) -> String {
    if root {
        format!("su -c {}", quote(command))
    } else {
        command.into()
    }
}

pub fn friendly_model<'a>(model: &'a str, market: Option<&'a str>) -> &'a str {
    // Regional POCO X7 Pro model IDs. The rodin codename is shared with another model.
    match model.trim() {
        "2412DPC0AI" | "2412DPC0AG" => "POCO X7 Pro",
        _ => market
            .filter(|name| !name.eq_ignore_ascii_case("unknown"))
            .unwrap_or(model),
    }
}

fn usb_devpath(path: &str) -> bool {
    path.starts_with("usb:")
        || path.starts_with("/dev/bus/usb/")
        || path.to_ascii_lowercase().starts_with(r"\\?\usb#")
}

fn folder_command(path: &str, root: bool) -> String {
    // A slash cannot occur inside a basename. This keeps literal newlines unambiguous,
    // with stat batched by find rather than one launch per item.
    let listing = format!(
        "cd {} && if command -v stat >/dev/null 2>&1; then printf M; find . -mindepth 1 -maxdepth 1 \\( -type d -o -type f \\) -exec stat -c '%f %s %Y %n/' '{{}}' +; else printf D; find . -mindepth 1 -maxdepth 1 -type d -print0; fi",
        quote(path)
    );
    format!("{} && printf 'FENRIR-END\\000'", as_user(&listing, root))
}

fn parse_entries(bytes: &[u8], parent: &str) -> io::Result<Vec<Entry<String>>> {
    let records = bytes.strip_suffix(b"FENRIR-END\0").ok_or_else(|| {
        io::Error::other("Directory enumeration did not complete. Check permissions or reconnect.")
    })?;
    let mut entries = Vec::new();
    if let Some(mut records) = records.strip_prefix(b"M") {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "ADB returned invalid directory metadata.",
            )
        };
        while !records.is_empty() {
            let header = records
                .windows(3)
                .position(|part| part == b" ./")
                .ok_or_else(invalid)?;
            let mut fields = std::str::from_utf8(&records[..header])
                .map_err(|_| invalid())?
                .split_whitespace();
            let mode = fields
                .next()
                .and_then(|mode| u32::from_str_radix(mode, 16).ok())
                .ok_or_else(invalid)?;
            let bytes = fields
                .next()
                .and_then(|bytes| bytes.parse::<u64>().ok())
                .ok_or_else(invalid)?;
            let modified = fields
                .next()
                .and_then(|date| date.parse::<i64>().ok())
                .ok_or_else(invalid)?;
            records = &records[header + 3..];
            let end = records
                .iter()
                .position(|byte| *byte == b'/')
                .ok_or_else(invalid)?;
            let name = std::str::from_utf8(&records[..end]).map_err(|_| invalid())?;
            if name.is_empty()
                || name == "."
                || name == ".."
                || records.get(end + 1) != Some(&b'\n')
            {
                return Err(invalid());
            }
            records = &records[end + 2..];
            let expandable = mode & 0xf000 == 0x4000;
            if expandable || mode & 0xf000 == 0x8000 {
                entries.push(Entry {
                    path: format!("{parent}/{name}"),
                    label: name.into(),
                    bytes: (!expandable).then_some(bytes),
                    expandable,
                    modified: Some(modified),
                    hidden: name.starts_with('.'),
                });
            }
            if entries.len() > 5_000 {
                return Err(io::Error::other(
                    "This directory exceeds the 5,000-entry browsing limit.",
                ));
            }
        }
    } else if let Some(records) = records.strip_prefix(b"D") {
        entries = parse_folders(records)?
            .into_iter()
            .map(|name| {
                let hidden = name.starts_with('.');
                let mut entry = Entry::folder(format!("{parent}/{name}"), name);
                entry.hidden = hidden;
                entry
            })
            .collect();
    } else {
        return Err(io::Error::other(
            "ADB returned an unrecognized directory listing.",
        ));
    }
    entries.sort_unstable_by(|left, right| {
        right
            .expandable
            .cmp(&left.expandable)
            .then_with(|| left.label.cmp(&right.label))
    });
    entries.dedup_by(|left, right| left.path == right.path);
    Ok(entries)
}

fn parse_folders(bytes: &[u8]) -> io::Result<Vec<String>> {
    if !bytes.is_empty() && bytes.last() != Some(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ADB returned an incomplete folder list.",
        ));
    }
    let mut names = Vec::new();
    for entry in bytes
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let name = std::str::from_utf8(entry)
            .ok()
            .and_then(|entry| entry.strip_prefix("./"))
            .filter(|name| !name.is_empty() && *name != "." && *name != ".." && !name.contains('/'))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "The folder list includes a name Fenrir cannot safely represent.",
                )
            })?;
        names.push(name.to_owned());
        if names.len() > 5_000 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "This directory exceeds the 5,000-folder browsing limit.",
            ));
        }
    }
    names.sort_unstable();
    names.dedup();
    Ok(names)
}

fn checked(output: Output) -> io::Result<Vec<u8>> {
    if output.success {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let detail: String = error
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    Err(io::Error::other(if detail.is_empty() {
        "ADB command failed.".into()
    } else {
        detail
    }))
}

fn capture(mut command: Command, timeout: Duration) -> io::Result<Output> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    // Read both streams concurrently so a full pipe cannot deadlock the child.
    let stdout = thread::spawn(move || read_output(stdout));
    let stderr = thread::spawn(move || read_output(stderr));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            state => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(state.err().unwrap_or_else(|| {
                    io::Error::new(io::ErrorKind::TimedOut, "ADB command timed out.")
                }));
            }
        }
    }?;
    Ok(Output {
        success: status.success(),
        stdout: stdout
            .join()
            .map_err(|_| io::Error::other("ADB stdout reader failed."))??,
        stderr: stderr
            .join()
            .map_err(|_| io::Error::other("ADB stderr reader failed."))??,
    })
}

fn read_output(input: impl Read) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    input.take((MAX_OUTPUT + 1) as u64).read_to_end(&mut data)?;
    if data.len() > MAX_OUTPUT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ADB output exceeded the browsing limit.",
        ));
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(success: bool, data: &str, error: &str) -> Output {
        Output {
            success,
            stdout: data.as_bytes().into(),
            stderr: error.as_bytes().into(),
        }
    }

    fn device(transport: u32) -> Device {
        parse_devices(&format!(
            "SERIAL123 device usb:1 model:Test_Phone transport_id:{transport}"
        ))
        .remove(0)
    }

    #[test]
    fn tracker_negotiates_the_local_host_service_and_reads_frames() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let expected = b"0014host:track-devices-l";
            let mut request = [0; 24];
            client.read_exact(&mut request).unwrap();
            assert_eq!(&request, expected);
            let body = "SERIAL123 device usb:1 transport_id:1\n";
            write!(client, "OKAY{:04x}{body}", body.len()).unwrap();
        });
        let mut client = connect_tracker(address).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        assert_eq!(read_snapshot(&mut client).unwrap()[0].serial, "SERIAL123");
        server.join().unwrap();
    }

    #[test]
    fn authoritative_end_marker_rejects_partial_exec_out() {
        let entries = parse_entries(
            b"M41ed 4096 1767225600 ./line\nbreak/\n81a4 18 1767225600 ./.file/\nFENRIR-END\0",
            "/storage",
        )
        .unwrap();
        assert_eq!(entries[0].label, "line\nbreak");
        assert!(entries[0].expandable);
        assert_eq!(entries[1].bytes, Some(18));
        assert!(entries[1].hidden);
        assert_eq!(entries[1].modified, Some(1_767_225_600));
        assert!(parse_entries(b"M81a4 2 0 ./partial/\n", "/storage").is_err());
        assert_eq!(
            parse_entries(b"D./folder\0FENRIR-END\0", "/storage").unwrap()[0].path,
            "/storage/folder"
        );
    }

    #[test]
    fn only_known_models_and_transport_markers_are_resolved() {
        assert_eq!(friendly_model("2412DPC0AI", None), "POCO X7 Pro");
        assert_eq!(friendly_model("rodin", None), "rodin");
        assert_eq!(
            friendly_model("raw-id", Some("Marketing name")),
            "Marketing name"
        );
        assert!(usb_devpath("usb:3-1"));
        assert!(!usb_devpath("unknown"));
        assert_eq!(
            parse_devices("text:maybe device transport_id:1")[0].connection,
            "Unknown"
        );
    }

    #[test]
    fn parses_multiple_devices_and_connection_states() {
        let list = parse_devices(
            "List of devices attached\r\nA device usb:1 model:Test_Phone transport_id:2\r\n192.168.0.10:5555 unauthorized transport_id:3\r\nB offline\r\nemulator-5554 device\r\n",
        );
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].state, DeviceState::Authorized);
        assert_eq!(list[0].model, "Test Phone");
        assert_eq!(list[0].connection, "USB");
        assert_eq!(list[1].state, DeviceState::Unauthorized);
        assert_eq!(list[1].connection, "Wireless / TCP");
        assert_eq!(list[2].state, DeviceState::Offline);
        assert_eq!(list[3].connection, "Emulator");
    }

    #[test]
    fn notification_frames_preserve_empty_disconnect_and_reconnect() {
        fn frame(body: &str) -> String {
            format!("{:04x}{body}", body.len())
        }
        let stream = frame("SERIAL123 device usb:1 transport_id:1\n")
            + &frame("")
            + &frame("SERIAL123 device usb:2 transport_id:2\n");
        let mut stream = stream.as_bytes();
        let first = read_snapshot(&mut stream).unwrap();
        let mut disconnected = read_snapshot(&mut stream).unwrap();
        assert!(disconnected.is_empty());
        keep_selected(&mut disconnected, &first, Some("SERIAL123"));
        assert_eq!(disconnected[0].state, DeviceState::Disconnected);
        let again = read_snapshot(&mut stream).unwrap();
        assert_eq!(again[0].state, DeviceState::Authorized);
        assert_ne!(first[0].transport, again[0].transport);
        assert!(read_snapshot(&mut &b"xyz1"[..]).is_err());
    }

    #[test]
    fn probes_an_authorized_serial_and_distinguishes_storage_capabilities() {
        let mut roots = RootChecks::default();
        let mut calls = 0;
        let capabilities = probe(&device(1), &mut roots, |args, _| {
            assert_eq!(&args[..4], ["-s", "SERIAL123", "shell", "-T"]);
            calls += 1;
            Ok(match calls {
                1 => output(
                    true,
                    "model=Test Phone\nandroid=15\nshared=1\ntar=1\nbrowse=1\nsizes=1\n",
                    "",
                ),
                2 => {
                    assert_eq!(&args[4..], ["su", "-c", "id"]);
                    output(true, "uid=0(root) gid=0(root)", "")
                }
                _ => output(false, "", "Permission denied"),
            })
        })
        .unwrap();
        assert_eq!(calls, 3);
        assert_eq!(capabilities.root, Root::Verified);
        assert_eq!(capabilities.android, "15");
        assert!(
            capabilities.shared && capabilities.tar && capabilities.browse && capabilities.sizes
        );
        assert!(!capabilities.private);
    }

    #[test]
    fn unauthorized_and_offline_devices_are_not_probed() {
        for state in [
            DeviceState::Unauthorized,
            DeviceState::Offline,
            DeviceState::Disconnected,
        ] {
            let mut row = device(1);
            row.state = state;
            assert!(
                probe(&row, &mut RootChecks::default(), |_, _| panic!(
                    "unexpected ADB command"
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn root_requires_success_and_exact_uid_zero() {
        for result in [
            output(false, "uid=0(root)", ""),
            output(true, "uid=2000(shell)", ""),
            output(true, "uid=0000", ""),
            output(true, "uid=01", ""),
        ] {
            assert_ne!(classify_root(Ok(result)), Root::Verified);
        }
        assert_eq!(
            classify_root(Ok(output(false, "", "su: not found"))),
            Root::Unavailable
        );
        assert_eq!(
            classify_root(Ok(output(false, "", "Permission denied"))),
            Root::Denied
        );
    }

    #[test]
    fn root_prompts_are_not_repeated_after_denial_or_timeout() {
        for outcome in [Root::Denied, Root::TimedOut] {
            let mut roots = RootChecks::default();
            let result = roots.check(&device(1), &mut |_, _| {
                if outcome == Root::Denied {
                    Ok(output(false, "", "Denied"))
                } else {
                    Err(io::Error::from(io::ErrorKind::TimedOut))
                }
            });
            assert_eq!(result, outcome);
            roots.observe(&[]);
            assert_eq!(
                roots.check(&device(2), &mut |_, _| panic!("repeated su")),
                outcome
            );
        }
    }

    #[test]
    fn transport_loss_does_not_latch_a_root_failure() {
        let mut roots = RootChecks::default();
        assert_eq!(
            roots.check(&device(1), &mut |_, _| Ok(output(
                false,
                "",
                "adb.exe: device 'SERIAL123' not found"
            ))),
            Root::Inconclusive
        );
        roots.observe(&[]);
        assert_eq!(
            roots.check(&device(2), &mut |_, _| Ok(output(true, "uid=0(root)", ""))),
            Root::Verified
        );
    }

    #[test]
    fn verified_root_is_rechecked_after_a_reconnect() {
        let mut roots = RootChecks::default();
        assert_eq!(
            roots.check(&device(1), &mut |_, _| Ok(output(true, "uid=0(root)", ""))),
            Root::Verified
        );
        assert_eq!(
            roots.check(&device(1), &mut |_, _| panic!("duplicate probe")),
            Root::Verified
        );
        roots.observe(&[]);
        assert_eq!(
            roots.check(&device(2), &mut |_, _| Ok(output(false, "", "denied"))),
            Root::Denied
        );
    }

    #[test]
    fn folders_handle_spaces_quotes_newlines_and_reject_ambiguous_paths() {
        assert_eq!(
            parse_folders(b"./A folder\0./it's here\0./line\nbreak\0").unwrap(),
            ["A folder", "it's here", "line\nbreak"]
        );
        for bad in [&b"./../escape\0"[..], b"./truncated", b"./invalid\xff\0"] {
            assert!(parse_folders(bad).is_err());
        }
        assert_eq!(quote("/storage/it's"), "'/storage/it'\\''s'");
        assert!(folder_command("/storage/it's", true).starts_with("su -c 'cd "));
    }

    #[test]
    fn idle_child_fixture() {
        if env::var_os("FENRIR_TEST_IDLE_CHILD").is_some() {
            thread::sleep(Duration::from_secs(2));
        }
    }

    #[test]
    fn command_timeout_reaps_a_child() {
        let mut child = Command::new(env::current_exe().unwrap());
        child
            .args(["--exact", "adb::tests::idle_child_fixture"])
            .env("FENRIR_TEST_IDLE_CHILD", "1");
        let error = capture(child, Duration::from_millis(80)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
