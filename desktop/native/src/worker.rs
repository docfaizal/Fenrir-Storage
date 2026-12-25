use std::path::PathBuf;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::adb::{Adb, Capabilities, Device, RootChecks};
use crate::browser::{self, Entry, Record};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Backup,
    Destination,
    Restore,
}

pub enum Request {
    Refresh(u64),
    Roster(Vec<Device>),
    Probe(u64, Device),
    Remote {
        panel: Panel,
        location: u64,
        index: usize,
        serial: String,
        path: String,
        root: bool,
    },
    Local {
        location: u64,
        index: usize,
        path: PathBuf,
    },
    MeasureRemote {
        location: u64,
        revision: u64,
        serial: String,
        paths: Vec<String>,
        root: bool,
    },
    MeasureLocal {
        location: u64,
        revision: u64,
        paths: Vec<(PathBuf, Option<u64>)>,
    },
}

pub enum Event {
    Host(u64, Result<(String, Vec<Device>), String>),
    Devices(u64, Option<Vec<Device>>),
    Probed(u64, Result<Capabilities, String>),
    Remote(Panel, u64, usize, Result<Vec<Entry<String>>, String>),
    Local(u64, usize, Result<Vec<Entry<PathBuf>>, String>),
    Catalog(u64, Result<Vec<Record>, String>),
    Measured(Panel, u64, u64, Result<u64, String>),
    Picked(Panel, Option<PathBuf>),
}

pub fn publish(tx: &SyncSender<Event>, context: &egui::Context, event: Event) {
    if tx.send(event).is_ok() {
        context.request_repaint();
    }
}

pub fn run(requests: Receiver<Request>, tx: SyncSender<Event>, context: egui::Context) {
    let mut adb = None;
    let mut tracker = None;
    let mut roots = RootChecks::default();
    for request in requests {
        let event = match request {
            Request::Refresh(ticket) => {
                // Drop the old notification client on the worker, never on the GUI thread.
                drop(tracker.take());
                let result = Adb::discover().and_then(|candidate| {
                    let info = candidate.start()?;
                    adb = Some(candidate);
                    Ok(info)
                });
                if result.is_err() {
                    adb = None;
                }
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
            Request::Roster(devices) => {
                roots.observe(&devices);
                continue;
            }
            Request::Probe(ticket, device) => Event::Probed(
                ticket,
                with_adb(adb.as_ref(), |adb| adb.probe(&device, &mut roots)),
            ),
            Request::Remote {
                panel,
                location,
                index,
                serial,
                path,
                root,
            } => {
                let result =
                    with_adb(adb.as_ref(), |adb| adb.folders(&serial, &path, root)).map(|names| {
                        names
                            .into_iter()
                            .map(|name| Entry {
                                path: format!("{path}/{name}"),
                                label: name,
                                bytes: None,
                                expandable: true,
                            })
                            .collect()
                    });
                Event::Remote(panel, location, index, result)
            }
            Request::Local {
                location,
                index,
                path,
            } => {
                let mut folders = message(browser::local_folders(&path));
                if index == 0 {
                    let catalog = message(browser::legacy_catalog(&path));
                    let history = catalog.map(|(archives, history)| {
                        if let Ok(folders) = &mut folders {
                            folders.extend(archives);
                        }
                        history
                    });
                    publish(&tx, &context, Event::Catalog(location, history));
                }
                Event::Local(location, index, folders)
            }
            Request::MeasureRemote {
                location,
                revision,
                serial,
                paths,
                root,
            } => {
                let result = with_adb(adb.as_ref(), |adb| {
                    let deadline = Instant::now() + Duration::from_secs(20);
                    let mut total = 0_u64;
                    for path in paths {
                        let remaining = deadline.saturating_duration_since(Instant::now());
                        if remaining.is_zero() {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "Measurement timed out. Select fewer folders.",
                            ));
                        }
                        total = add(total, adb.folder_size(&serial, &path, root, remaining)?)?;
                    }
                    Ok(total)
                });
                Event::Measured(Panel::Backup, location, revision, result)
            }
            Request::MeasureLocal {
                location,
                revision,
                paths,
            } => {
                let deadline = Instant::now() + Duration::from_secs(15);
                let result = paths.into_iter().try_fold(0_u64, |total, (path, known)| {
                    let bytes = match known {
                        Some(bytes) => bytes,
                        None => browser::local_size(&path, deadline)?,
                    };
                    add(total, bytes)
                });
                Event::Measured(Panel::Restore, location, revision, message(result))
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
