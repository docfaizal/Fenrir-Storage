use super::Device;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

// Shell v2 keeps binary streams, stderr and the exit status separate. Using the
// existing local ADB server also avoids the Windows adb.exe text-mode stdio pipes.
const STDIN: u8 = 0;
const STDOUT: u8 = 1;
const STDERR: u8 = 2;
const EXIT: u8 = 3;
const CLOSE_STDIN: u8 = 4;
const INPUT_CHUNK: usize = 32 * 1024;
const STDERR_LIMIT: usize = 8192;

pub(crate) fn connect<'a>(
    device: &Device,
    script: &str,
    cancelled: &'a AtomicBool,
    idle_limit: Duration,
) -> io::Result<(ShellOutput<'a>, ShellInput<'a>)> {
    let address = SocketAddr::from(([127, 0, 0, 1], 5037));
    let selection = device.transport.as_ref().map_or_else(
        || format!("host:transport:{}", device.serial),
        |id| format!("host:transport-id:{id}"),
    );
    connect_to(address, &selection, script, cancelled, idle_limit)
}

fn connect_to<'a>(
    address: SocketAddr,
    selection: &str,
    script: &str,
    cancelled: &'a AtomicBool,
    idle_limit: Duration,
) -> io::Result<(ShellOutput<'a>, ShellInput<'a>)> {
    let timeout = Duration::from_secs(3);
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    request(&mut stream, selection)?;
    request(&mut stream, &format!("shell,v2,raw:{script}"))?;
    let interval = Duration::from_millis(250);
    stream.set_read_timeout(Some(interval))?;
    stream.set_write_timeout(Some(interval))?;
    stream.set_nodelay(true)?;
    let state = Arc::new(Activity {
        cancelled,
        start: Instant::now(),
        last: AtomicU64::new(0),
        idle_limit,
    });
    let input = ShellInput {
        wire: Wire {
            stream: stream.try_clone()?,
            state: state.clone(),
        },
        closed: false,
    };
    let output = ShellOutput {
        wire: Wire { stream, state },
        remaining: 0,
        stderr: Vec::new(),
        exited: false,
    };
    Ok((output, input))
}

fn request(stream: &mut TcpStream, service: &str) -> io::Result<()> {
    let length = u16::try_from(service.len()).map_err(io::Error::other)?;
    write!(stream, "{length:04x}")?;
    stream.write_all(service.as_bytes())?;
    let mut response = [0; 4];
    stream.read_exact(&mut response)?;
    if &response != b"OKAY" {
        return Err(io::Error::other(
            "ADB could not open a binary session on the selected device. Refresh the connection and retry.",
        ));
    }
    Ok(())
}

struct Activity<'a> {
    cancelled: &'a AtomicBool,
    start: Instant,
    last: AtomicU64,
    idle_limit: Duration,
}

impl Activity<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "Transfer cancelled.",
            ));
        }
        let elapsed = self.start.elapsed().as_millis() as u64;
        if elapsed.saturating_sub(self.last.load(Ordering::Relaxed))
            > self.idle_limit.as_millis() as u64
        {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "The Android data stream stopped responding.",
            ));
        }
        Ok(())
    }
}

struct Wire<'a> {
    stream: TcpStream,
    state: Arc<Activity<'a>>,
}

impl Wire<'_> {
    fn wait(
        &mut self,
        mut transfer: impl FnMut(&mut TcpStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        loop {
            self.state.check()?;
            match transfer(&mut self.stream) {
                Ok(bytes) => {
                    if bytes != 0 {
                        self.state.last.fetch_max(
                            self.state.start.elapsed().as_millis() as u64,
                            Ordering::Relaxed,
                        );
                    }
                    return Ok(bytes);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
    }

    fn abort(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl Read for Wire<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.wait(|stream| stream.read(bytes))
    }
}

impl Write for Wire<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.wait(|stream| stream.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) struct ShellOutput<'a> {
    wire: Wire<'a>,
    remaining: usize,
    stderr: Vec<u8>,
    exited: bool,
}

impl ShellOutput<'_> {
    pub(crate) fn abort(&self) {
        self.wire.abort();
    }

    fn discard_stderr(&mut self, mut length: usize) -> io::Result<()> {
        let mut bytes = [0; 1024];
        while length != 0 {
            let count = length.min(bytes.len());
            self.wire.read_exact(&mut bytes[..count])?;
            let keep = count.min(STDERR_LIMIT.saturating_sub(self.stderr.len()));
            self.stderr.extend_from_slice(&bytes[..keep]);
            length -= count;
        }
        Ok(())
    }
}

impl Read for ShellOutput<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() || self.exited {
            return Ok(0);
        }
        while self.remaining == 0 {
            let mut header = [0; 5];
            self.wire.read_exact(&mut header).map_err(|error| {
                if error.kind() == io::ErrorKind::UnexpectedEof {
                    io::Error::new(
                        error.kind(),
                        "The Android data stream closed before reporting completion.",
                    )
                } else {
                    error
                }
            })?;
            let length = u32::from_le_bytes(header[1..].try_into().expect("four-byte frame size"));
            match header[0] {
                STDOUT => self.remaining = length as usize,
                STDERR => self.discard_stderr(length as usize)?,
                EXIT if length == 1 => {
                    let mut status = [0];
                    self.wire.read_exact(&mut status)?;
                    self.exited = true;
                    if status[0] == 0 {
                        return Ok(0);
                    }
                    let message = String::from_utf8_lossy(&self.stderr);
                    return Err(io::Error::other(format!(
                        "Android command exited with status {}. {}",
                        status[0],
                        message.trim()
                    )));
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "ADB sent an invalid binary shell frame.",
                    ));
                }
            }
        }
        let limit = self.remaining.min(bytes.len());
        let read = self.wire.read(&mut bytes[..limit])?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "The Android data stream was interrupted.",
            ));
        }
        self.remaining -= read;
        Ok(read)
    }
}

pub(crate) struct ShellInput<'a> {
    wire: Wire<'a>,
    closed: bool,
}

impl ShellInput<'_> {
    pub(crate) fn close(mut self) -> io::Result<()> {
        self.wire.write_all(&[CLOSE_STDIN, 0, 0, 0, 0])?;
        self.closed = true;
        Ok(())
    }
}

impl Write for ShellInput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(INPUT_CHUNK);
        if count == 0 {
            return Ok(0);
        }
        let mut header = [STDIN; 5];
        header[1..].copy_from_slice(&(count as u32).to_le_bytes());
        self.wire.write_all(&header)?;
        self.wire.write_all(&bytes[..count])?;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ShellInput<'_> {
    fn drop(&mut self) {
        if !self.closed {
            self.wire.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    fn server(run: impl FnOnce(&mut TcpStream) + Send + 'static) -> (SocketAddr, JoinHandle<()>) {
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            for expected in ["host:transport-id:17", "shell,v2,raw:tar -cf - ."] {
                let mut length = [0; 4];
                socket.read_exact(&mut length).unwrap();
                let length =
                    usize::from_str_radix(std::str::from_utf8(&length).unwrap(), 16).unwrap();
                let mut request = vec![0; length];
                socket.read_exact(&mut request).unwrap();
                assert_eq!(request, expected.as_bytes());
                socket.write_all(b"OKAY").unwrap();
            }
            run(&mut socket);
        });
        (address, worker)
    }

    fn send(socket: &mut TcpStream, id: u8, bytes: &[u8]) {
        socket.write_all(&[id]).unwrap();
        socket
            .write_all(&(bytes.len() as u32).to_le_bytes())
            .unwrap();
        socket.write_all(bytes).unwrap();
    }

    #[test]
    fn keeps_binary_stdin_and_stdout_exact_across_frames() {
        const BYTES: &[u8] = b"a\n\rb\r\n\x1a\x00\xff";
        let (address, worker) = server(|socket| {
            let mut packet = [0; 5 + BYTES.len()];
            socket.read_exact(&mut packet).unwrap();
            assert_eq!(packet[0], STDIN);
            assert_eq!(&packet[5..], BYTES);
            let mut close = [0; 5];
            socket.read_exact(&mut close).unwrap();
            assert_eq!(close, [CLOSE_STDIN, 0, 0, 0, 0]);
            send(socket, STDOUT, &BYTES[..3]);
            send(socket, STDERR, b"separate diagnostic\n");
            send(socket, STDOUT, &BYTES[3..]);
            send(socket, EXIT, &[0]);
        });
        let cancelled = AtomicBool::new(false);
        let (mut output, mut input) = connect_to(
            address,
            "host:transport-id:17",
            "tar -cf - .",
            &cancelled,
            Duration::from_secs(3),
        )
        .unwrap();
        input.write_all(BYTES).unwrap();
        input.close().unwrap();
        let mut actual = Vec::new();
        output.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, BYTES);
        worker.join().unwrap();
    }

    #[test]
    fn requires_a_success_exit_before_completing_a_transfer() {
        for expected_status in [None, Some(2)] {
            let (address, worker) = server(move |socket| {
                let mut close = [0; 5];
                socket.read_exact(&mut close).unwrap();
                send(socket, STDOUT, b"partial\n");
                if let Some(status) = expected_status {
                    send(socket, STDERR, b"fixture read failed\n");
                    send(socket, EXIT, &[status]);
                }
            });
            let cancelled = AtomicBool::new(false);
            let (mut output, input) = connect_to(
                address,
                "host:transport-id:17",
                "tar -cf - .",
                &cancelled,
                Duration::from_secs(3),
            )
            .unwrap();
            input.close().unwrap();
            let mut bytes = Vec::new();
            let error = output.read_to_end(&mut bytes).unwrap_err();
            assert_eq!(bytes, b"partial\n");
            if expected_status.is_some() {
                assert!(error.to_string().contains("fixture read failed"));
            } else {
                assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
            }
            worker.join().unwrap();
        }
    }
}
