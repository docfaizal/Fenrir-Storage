use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::adb::{Adb, Capabilities, Device, RootChecks};
use crate::browser::{self, Entry, Record};
use crate::transfer::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Android,
    Windows,
}

pub enum RemoteRequest {
    Refresh(u64),
    Roster(Vec<Device>),
    Probe(u64, Device),
    Browse {
        epoch: u64,
        index: usize,
        serial: String,
        path: String,
        root: bool,
    },
    Measure {
        epoch: u64,
        revision: u64,
        serial: String,
        paths: Vec<(String, Option<u64>)>,
        root: bool,
    },
}

pub enum LocalRequest {
    Drives(u64),
    Browse {
        epoch: u64,
        index: usize,
        path: PathBuf,
    },
    History(PathBuf),
    Measure {
        epoch: u64,
        revision: u64,
        paths: Vec<(PathBuf, Option<u64>)>,
    },
}

pub struct Listing<K> {
    pub entries: Result<Vec<Entry<K>>, String>,
    pub elapsed: Duration,
    pub available: Option<u64>,
}

pub enum Event {
    Host(u64, Result<(String, Vec<Device>), String>),
    Devices(u64, Option<Vec<Device>>),
    Probed(u64, Result<Capabilities, String>),
    Remote(u64, usize, Listing<String>),
    Local(u64, usize, Listing<PathBuf>),
    Drives(u64, Vec<Entry<PathBuf>>),
    History(PathBuf, Result<Vec<Record>, String>),
    Measured(Pane, u64, u64, Result<u64, String>),
    Picked(Option<PathBuf>),
    TransferProgress(Progress),
    TransferFinished(Result<String, String>),
}

pub fn publish(tx: &SyncSender<Event>, context: &egui::Context, event: Event) {
    if tx.send(event).is_ok() {
        context.request_repaint();
    }
}

pub fn run_remote(
    requests: Receiver<RemoteRequest>,
    tx: SyncSender<Event>,
    context: egui::Context,
    current: Arc<AtomicU64>,
) {
    let mut adb = None;
    let mut tracker = None;
    let mut roots = RootChecks::default();
    for request in requests {
        let event = match request {
            RemoteRequest::Refresh(ticket) => {
                drop(tracker.take());
                adb = None;
                let result = Adb::discover().and_then(|candidate| {
                    let info = candidate.start()?;
                    adb = Some(candidate);
                    Ok(info)
                });
                publish(&tx, &context, Event::Host(ticket, message(result)));
                if let Some(adb) = &adb {
                    let events = tx.clone();
                    let repaint = context.clone();
                    match adb.track(move |devices| {
                        publish(&events, &repaint, Event::Devices(ticket, devices))
                    }) {
                        Ok(watcher) => tracker = Some(watcher),
                        Err(_) => publish(&tx, &context, Event::Devices(ticket, None)),
                    }
                }
                continue;
            }
            RemoteRequest::Roster(devices) => {
                roots.observe(&devices);
                continue;
            }
            RemoteRequest::Probe(ticket, device) => Event::Probed(
                ticket,
                with_adb(adb.as_ref(), |adb| adb.probe(&device, &mut roots)),
            ),
            RemoteRequest::Browse {
                epoch,
                index,
                serial,
                path,
                root,
            } => {
                if current.load(Ordering::Relaxed) != epoch {
                    continue;
                }
                let started = Instant::now();
                let entries = with_adb(adb.as_ref(), |adb| adb.entries(&serial, &path, root));
                Event::Remote(
                    epoch,
                    index,
                    Listing {
                        entries,
                        elapsed: started.elapsed(),
                        available: None,
                    },
                )
            }
            RemoteRequest::Measure {
                epoch,
                revision,
                serial,
                paths,
                root,
            } => {
                if current.load(Ordering::Relaxed) != epoch {
                    continue;
                }
                let result = with_adb(adb.as_ref(), |adb| {
                    let deadline = Instant::now() + Duration::from_secs(20);
                    paths.into_iter().try_fold(0_u64, |total, (path, known)| {
                        if current.load(Ordering::Relaxed) != epoch {
                            return Err(std::io::Error::other("Android storage changed."));
                        }
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "Measurement timed out. Select fewer folders.",
                            ));
                        }
                        let bytes = match known {
                            Some(bytes) => bytes,
                            None => adb.folder_size(&serial, &path, root, remaining)?,
                        };
                        add(total, bytes)
                    })
                });
                Event::Measured(Pane::Android, epoch, revision, result)
            }
        };
        publish(&tx, &context, event);
    }
}

pub fn run_local(
    requests: Receiver<LocalRequest>,
    tx: SyncSender<Event>,
    context: egui::Context,
    current: Arc<AtomicU64>,
) {
    for request in requests {
        let event = match request {
            LocalRequest::Drives(epoch) => Event::Drives(epoch, browser::windows_drives()),
            LocalRequest::Browse { epoch, index, path } => {
                if current.load(Ordering::Relaxed) != epoch {
                    continue;
                }
                let started = Instant::now();
                let entries = message(browser::local_entries(&path));
                let elapsed = started.elapsed();
                let available = if entries.is_ok() {
                    browser::disk_space(&path)
                } else {
                    None
                };
                Event::Local(
                    epoch,
                    index,
                    Listing {
                        entries,
                        elapsed,
                        available,
                    },
                )
            }
            LocalRequest::History(path) => {
                let result = message(browser::legacy_catalog(&path)).map(|(_, history)| history);
                Event::History(path, result)
            }
            LocalRequest::Measure {
                epoch,
                revision,
                paths,
            } => {
                if current.load(Ordering::Relaxed) != epoch {
                    continue;
                }
                let deadline = Instant::now() + Duration::from_secs(15);
                let result = paths.into_iter().try_fold(0_u64, |total, (path, known)| {
                    let bytes = match known {
                        Some(bytes) => bytes,
                        None => browser::local_size(&path, deadline)?,
                    };
                    add(total, bytes)
                });
                Event::Measured(Pane::Windows, epoch, revision, message(result))
            }
        };
        publish(&tx, &context, event);
    }
}

fn message<T>(result: std::io::Result<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())
}

fn with_adb<T>(
    adb: Option<&Adb>,
    job: impl FnOnce(&Adb) -> std::io::Result<T>,
) -> Result<T, String> {
    message(job(adb.ok_or_else(|| String::from("ADB is unavailable."))?))
}

fn add(total: u64, size: u64) -> std::io::Result<u64> {
    total
        .checked_add(size)
        .ok_or_else(|| std::io::Error::other("Selected size overflow."))
}
