//! Writing a shard's recording to its file (`docs/spec/toolkit/recorder.md`, "Commands and files").
//!
//! A recording is written whole or not at all: into a temporary file of the folder, flushed to the disk, then given
//! its name, which is never one already taken. A name taken (two stops in the same millisecond) gets a number.
//!
//! Between a shard and its file a stopped recording sits in the shard's [`RecordingSlot`], outside the shard's inbox:
//! reserved from the moment `record.stop` takes it until its write ends, and kept there when the write fails, so no
//! cancelled command, full inbox or second stop can lose it.

use shard::Recording;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;

/// The extension of a recording file.
pub(crate) const EXTENSION: &str = "nvrec";

/// How many numbered names are tried after the plain one before giving up.
const NAME_TRIES: u32 = 1000;

/// The file name of shard `shard`'s recording stopped at `unix_ms` (milliseconds since 1970, UTC): sortable by time,
/// one per shard; `n` above 0 numbers a name already taken.
pub(crate) fn file_name(shard: u16, unix_ms: u128, n: u32) -> String {
    if n == 0 {
        format!("recording-{unix_ms:015}-shard{shard}.{EXTENSION}")
    } else {
        format!("recording-{unix_ms:015}-shard{shard}-{n}.{EXTENSION}")
    }
}

/// Writes `recording` into `dir` (created when missing) under a new name; its path. On an error nothing is left
/// under a recording's name, and the caller still has the recording.
///
/// # Errors
/// The operating system's error, or [`io::ErrorKind::AlreadyExists`] when no free name was found.
pub(crate) fn write(dir: &Path, recording: &Recording) -> io::Result<PathBuf> {
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    write_at(dir, recording, unix_ms)
}

/// The extension of a realm recording file.
pub(crate) const REALM_EXTENSION: &str = "nvrealm";

/// Writes the realm's recording into `dir` (created when missing) as `realm-<unix ms>.nvrealm`; its path.
///
/// # Errors
/// The operating system's error.
pub(crate) fn write_realm(dir: &Path, recording: &realm::RealmRecording) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    for n in 0..NAME_TRIES {
        let name = if n == 0 {
            format!("realm-{unix_ms:015}.{REALM_EXTENSION}")
        } else {
            format!("realm-{unix_ms:015}-{n}.{REALM_EXTENSION}")
        };
        let path = dir.join(name);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                use std::io::Write as _;
                file.write_all(recording.to_text().as_bytes())?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// [`write`] at a given time (tests of names taken).
pub(crate) fn write_at(dir: &Path, recording: &Recording, unix_ms: u128) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let shard = recording.header.shard;
    let (temporary, file) = create_temporary(dir, shard, unix_ms)?;
    let written = fill(file, &recording.to_text()).and_then(|()| publish(&temporary, dir, shard, unix_ms));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// A new temporary file in `dir`, hidden and without the recordings' extension.
fn create_temporary(dir: &Path, shard: u16, unix_ms: u128) -> io::Result<(PathBuf, File)> {
    for n in 0..NAME_TRIES {
        let path = dir.join(format!(".{}.part", file_name(shard, unix_ms, n)));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary file name",
    ))
}

/// Writes `text` and waits until the disk has it.
fn fill(mut file: File, text: &str) -> io::Result<()> {
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Gives the complete `temporary` file the first free recording name; never replaces a file.
fn publish(temporary: &Path, dir: &Path, shard: u16, unix_ms: u128) -> io::Result<PathBuf> {
    for n in 0..NAME_TRIES {
        let path = dir.join(file_name(shard, unix_ms, n));
        // A hard link fails when the name is taken, so two writers never take the same name.
        match fs::hard_link(temporary, &path) {
            Ok(()) => {
                let _ = fs::remove_file(temporary);
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            // A file system without hard links: a rename, onto a name nobody uses.
            Err(_) if fs::symlink_metadata(&path).is_err() => {
                fs::rename(temporary, &path)?;
                return Ok(path);
            }
            Err(_) => {}
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free recording file name",
    ))
}

/// How a recording is written: [`write`], or a test's stand-in.
pub(crate) type Writer = fn(&Path, &Recording) -> io::Result<PathBuf>;

/// One shard's stopped recordings on their way to a file (`docs/spec/toolkit/recorder.md` §5).
///
/// The shard thread moves it out of `Free` (a stop takes a recording); only the write moves it on (`Free` when
/// written, `Unwritten` when not), from the writer's own thread: neither the command that asked (it may be cancelled)
/// nor the shard's inbox (it may be full) is on that path. While it is not `Free`, no recording starts and no other
/// stop takes one, so a shard holds at most one stopped recording and a stop never loses it.
///
/// It also knows whether a recording runs in the shard and what the thread's end did with its recordings, so the
/// runtime's stop can tell, from outside the thread and whether or not the thread reached its end yet, if recording
/// work is left ([`RecordingSlot::unfinished`]).
#[derive(Debug, Default)]
pub(crate) struct RecordingSlot {
    state: Mutex<Inner>,
    /// Signalled when a write ends.
    written: Condvar,
}

#[derive(Debug, Default)]
struct Inner {
    held: SlotState,
    /// A recording runs in the shard (started and not taken by a stop or the thread's end).
    running: bool,
    /// The thread's end is done with its recordings ([`RecordingSlot::ended`]).
    ended: bool,
    /// Recordings the thread's end could not write.
    lost: usize,
}

/// What is left of a shard's recordings ([`RecordingSlot::unfinished`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Unfinished {
    /// A recording still runs, is being written, or waits for the thread's end to write it: worth waiting for.
    pub(crate) pending: bool,
    /// Recordings that will not be written any more (their last write failed).
    pub(crate) lost: usize,
}

#[derive(Debug, Default)]
enum SlotState {
    /// Nothing stopped is held.
    #[default]
    Free,
    /// A stopped recording is being written.
    Writing,
    /// A stopped recording whose file could not be written; the next stop retries it.
    Unwritten(Box<Recording>),
    /// The thread's end took the recording kept unwritten and writes it.
    Finishing,
}

/// What [`RecordingSlot::take`] found.
#[derive(Debug)]
pub(crate) enum Taken {
    /// No recording runs and none waits.
    Nothing,
    /// An earlier stop's recording is still being written: nothing was taken.
    Writing,
    /// The recording to write (the one kept unwritten, else the running one, stopped); the slot is reserved for it
    /// until [`RecordingSlot::write`] ends.
    Recording(Box<Recording>),
}

/// How a write ended.
#[derive(Debug)]
pub(crate) enum Written {
    /// The file.
    File(PathBuf),
    /// The file could not be written (the error); the recording is kept in the slot for the next stop.
    Kept(String),
}

/// Why a recording may not start now.
const WRITING: &str = "a stopped recording is being written; try again";
const WAITING: &str = "a stopped recording waits to be written; record.stop retries it";

impl RecordingSlot {
    fn state(&self) -> MutexGuard<'_, Inner> {
        // Nothing panics while holding the lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `start` (the flush and the shard's start) when nothing stopped is held, and notes the recording running
    /// when it started; else why not.
    ///
    /// # Errors
    /// Why a recording may not start: one is being written, or one waits to be written.
    pub(crate) fn start_when_free<E>(
        &self,
        start: impl FnOnce() -> Result<(), E>,
    ) -> Result<Result<(), E>, &'static str> {
        let mut state = self.state();
        match state.held {
            SlotState::Free => {
                let started = start();
                if started.is_ok() {
                    state.running = true;
                }
                Ok(started)
            }
            SlotState::Writing | SlotState::Finishing => Err(WRITING),
            SlotState::Unwritten(_) => Err(WAITING),
        }
    }

    /// Takes the recording a stop writes: the one kept unwritten, else `stop()`'s (the running one, stopped), and
    /// reserves the slot for its write. While a write runs it takes nothing and leaves the running recording alone.
    pub(crate) fn take(&self, stop: impl FnOnce() -> Option<Recording>) -> Taken {
        let mut state = self.state();
        match std::mem::take(&mut state.held) {
            held @ (SlotState::Writing | SlotState::Finishing) => {
                state.held = held;
                Taken::Writing
            }
            SlotState::Unwritten(recording) => {
                state.held = SlotState::Writing;
                Taken::Recording(recording)
            }
            SlotState::Free => {
                let stopped = stop();
                state.running = false;
                match stopped {
                    Some(recording) => {
                        state.held = SlotState::Writing;
                        Taken::Recording(Box::new(recording))
                    }
                    None => Taken::Nothing,
                }
            }
        }
    }

    /// Writes `recording` (taken with [`RecordingSlot::take`]) into `dir` on a thread of its own and ends the
    /// reservation from there: `Free` when written, the recording kept when not (an error or a panic of the writer).
    /// The outcome is also sent to the returned receiver; a caller that went away changes nothing.
    pub(crate) fn write(
        self: &Arc<Self>,
        dir: PathBuf,
        recording: Box<Recording>,
        writer: Writer,
    ) -> oneshot::Receiver<Written> {
        let (outcome, receiver) = oneshot::channel();
        // The recording travels in a parcel both sides can open: if no thread can be started, it is taken back here.
        let parcel = Arc::new(Mutex::new(Some(recording)));
        let slot = Arc::clone(self);
        let carried = Arc::clone(&parcel);
        let spawned = std::thread::Builder::new()
            .name("recording-writer".into())
            .spawn(move || {
                let recording = carried.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some(recording) = recording {
                    let _ = outcome.send(slot.write_now(&dir, recording, writer));
                }
            });
        if let Err(error) = spawned {
            let recording = parcel.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(recording) = recording {
                self.end(Err((format!("no thread to write it: {error}"), recording)));
            }
            // The receiver reports the writer gone: the recording is kept (the slot says so).
        }
        receiver
    }

    /// Writes on the calling thread and ends the reservation.
    fn write_now(&self, dir: &Path, recording: Box<Recording>, writer: Writer) -> Written {
        let written = catch_unwind(AssertUnwindSafe(|| writer(dir, &recording)));
        let outcome = match written {
            Ok(Ok(path)) => Ok(path),
            Ok(Err(error)) => Err((error.to_string(), recording)),
            Err(_) => Err(("writing it panicked".to_owned(), recording)),
        };
        self.end(outcome)
    }

    fn end(&self, outcome: Result<PathBuf, (String, Box<Recording>)>) -> Written {
        let mut state = self.state();
        let written = match outcome {
            Ok(path) => {
                state.held = SlotState::Free;
                Written::File(path)
            }
            Err((error, recording)) => {
                state.held = SlotState::Unwritten(recording);
                Written::Kept(error)
            }
        };
        drop(state);
        self.written.notify_all();
        written
    }

    /// The thread of the shard ends: waits up to `wait` for a write that runs, then takes the recording kept
    /// unwritten, if any, for a last try (the slot says so until [`RecordingSlot::ended`]).
    pub(crate) fn last(&self, wait: Duration) -> Option<Box<Recording>> {
        let deadline = Instant::now() + wait;
        let mut state = self.state();
        while matches!(state.held, SlotState::Writing) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::error!("a recording was still being written as the shard ended");
                return None;
            }
            state = self
                .written
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        match std::mem::take(&mut state.held) {
            SlotState::Unwritten(recording) => {
                state.held = SlotState::Finishing;
                Some(recording)
            }
            held => {
                state.held = held;
                None
            }
        }
    }

    /// The thread's end is done with its recordings (the one [`RecordingSlot::last`] gave, and the one that ran):
    /// `lost` of them could not be written. Nothing runs any more.
    pub(crate) fn ended(&self, lost: usize) {
        let mut state = self.state();
        state.running = false;
        state.ended = true;
        state.lost += lost;
        if matches!(state.held, SlotState::Finishing) {
            state.held = SlotState::Free;
        }
        drop(state);
        self.written.notify_all();
    }

    /// What is left of this shard's recordings: whether one still runs, is being written (by a stop's writer or the
    /// thread's end) or waits for the thread's end to write it; how many were lost.
    pub(crate) fn unfinished(&self) -> Unfinished {
        let state = self.state();
        let kept = matches!(state.held, SlotState::Unwritten(_));
        Unfinished {
            pending: state.running
                || matches!(state.held, SlotState::Writing | SlotState::Finishing)
                || (kept && !state.ended),
            // A write that failed after the thread's end: nothing will try it again.
            lost: state.lost + usize::from(kept && state.ended),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shard::record::{ContentStamp, RecordingHeader, Snapshot};
    use world::GameTime;

    fn recording(shard: u16) -> Recording {
        Recording {
            header: RecordingHeader {
                content: ContentStamp {
                    version: 1,
                    maps: 0,
                    portals: 0,
                    grid_bytes: 0,
                    digest: 0,
                },
                shard,
                channels: Vec::new(),
                seed: 1,
                tick_ms: 100,
                wall_start_us: 0,
            },
            snapshot: Snapshot {
                now: GameTime::from_millis(0),
                rng: [1, 2, 3, 4],
                next_tick: None,
                instances: Vec::new(),
                players: Vec::new(),
                free_players: Vec::new(),
                free_instances: Vec::new(),
                timers: Vec::new(),
                pins: Vec::new(),
                next_pin: game_api::PinKey::new(1),
                item_ids: world::items::ItemIds::new(),
                item_block: world::items::ItemBlock::default(),
                day: 0,
                next_joint: 0,
                next_group: 0,
                invitations: Vec::new(),
            },
            events: Vec::new(),
            truncated: false,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nosvibe-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Two stops in the same millisecond: the second gets a numbered name, the first file is untouched, and no
    /// temporary file is left.
    #[test]
    fn a_name_taken_gets_a_number_and_nothing_is_replaced() {
        let dir = scratch("taken");
        let first = write_at(&dir, &recording(1), 42).unwrap();
        let second = write_at(&dir, &recording(1), 42).unwrap();
        assert_eq!(first.file_name().unwrap(), "recording-000000000000042-shard1.nvrec");
        assert_eq!(second.file_name().unwrap(), "recording-000000000000042-shard1-1.nvrec");
        assert_eq!(fs::read_to_string(&first).unwrap(), recording(1).to_text());
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        let _ = fs::remove_dir_all(dir);
    }

    /// A folder that cannot be made: an error, and nothing written.
    #[test]
    fn a_folder_that_cannot_be_made_is_an_error() {
        let dir = scratch("blocked");
        fs::create_dir_all(&dir).unwrap();
        let blocked = dir.join("file");
        fs::write(&blocked, "not a folder").unwrap();
        assert!(write_at(&blocked, &recording(0), 7).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    /// A writer that waits for the test's word, then fails or writes as it is told.
    mod gated {
        use super::*;
        use std::sync::mpsc::{Receiver, Sender, channel};

        /// One gate per test thread is not possible (the writer runs on its own thread): one global gate, the
        /// tests that use it hold `SERIAL`.
        pub(super) static SERIAL: Mutex<()> = Mutex::new(());
        static GATE: Mutex<Option<Receiver<bool>>> = Mutex::new(None);

        pub(super) fn open() -> Sender<bool> {
            let (sender, receiver) = channel();
            *GATE.lock().unwrap() = Some(receiver);
            sender
        }

        /// Waits for the word: `true` writes into the folder, `false` fails.
        pub(super) fn writer(dir: &Path, recording: &Recording) -> io::Result<PathBuf> {
            let go = GATE.lock().unwrap().as_ref().unwrap().recv().unwrap();
            if go {
                write_at(dir, recording, 1)
            } else {
                Err(io::Error::other("the disk is full"))
            }
        }
    }

    fn panicking(_: &Path, _: &Recording) -> io::Result<PathBuf> {
        panic!("the writer broke")
    }

    fn events(recording: &Recording) -> usize {
        recording.events.len()
    }

    fn marked(n: usize) -> Recording {
        let mut recording = recording(0);
        recording.events = vec![shard::record::Event::Flush; n];
        recording
    }

    /// While a stop's write runs (and then fails), a `record.start` and a second `record.stop` change nothing: the
    /// start is refused, the stop takes nothing and leaves the shard's running recording alone. The failed write
    /// keeps the recording in the slot, the next stop takes that one (council K4).
    #[test]
    fn a_slot_is_reserved_from_the_take_to_the_end_of_the_write() {
        let _serial = gated::SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let gate = gated::open();
        let slot = Arc::new(RecordingSlot::default());
        let dir = scratch("reserved");
        let Taken::Recording(first) = slot.take(|| Some(marked(3))) else {
            panic!()
        };
        let outcome = slot.write(dir.clone(), first, gated::writer);

        assert_eq!(slot.start_when_free(|| Ok::<(), ()>(())), Err(WRITING));
        let mut asked = false;
        assert!(matches!(
            slot.take(|| {
                asked = true;
                Some(marked(5))
            }),
            Taken::Writing
        ));
        assert!(!asked, "the running recording is not stopped while another is written");

        gate.send(false).unwrap();
        let Ok(Written::Kept(error)) = outcome.blocking_recv() else {
            panic!()
        };
        assert!(error.contains("disk is full"), "{error}");
        assert_eq!(slot.start_when_free(|| Ok::<(), ()>(())), Err(WAITING));
        let Taken::Recording(kept) = slot.take(|| panic!("the kept one first")) else {
            panic!()
        };
        assert_eq!(events(&kept), 3);
        let outcome = slot.write(dir.clone(), kept, gated::writer);
        gate.send(true).unwrap();
        let Ok(Written::File(path)) = outcome.blocking_recv() else {
            panic!()
        };
        assert_eq!(
            Recording::from_text(&fs::read_to_string(path).unwrap()).unwrap(),
            marked(3)
        );
        assert_eq!(slot.start_when_free(|| Err::<(), u8>(7)), Ok(Err(7)));
        let _ = fs::remove_dir_all(dir);
    }

    /// The command that stopped it went away (cancelled) before the write failed, and no shard inbox is involved: the
    /// recording is kept all the same, for the next stop or the shard's end (council K4).
    #[test]
    fn a_failed_write_keeps_the_recording_without_its_caller_or_the_inbox() {
        let _serial = gated::SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let gate = gated::open();
        let slot = Arc::new(RecordingSlot::default());
        let Taken::Recording(recording) = slot.take(|| Some(marked(2))) else {
            panic!()
        };
        drop(slot.write(scratch("cancelled"), recording, gated::writer));
        gate.send(false).unwrap();
        // The shard ends: it waits for the write, then has the recording for a last try.
        let last = slot.last(Duration::from_secs(10)).expect("kept");
        assert_eq!(events(&last), 2);
        assert!(slot.last(Duration::ZERO).is_none(), "taken once");
    }

    /// A writer that panics keeps the recording too.
    #[test]
    fn a_panicking_writer_keeps_the_recording() {
        let slot = Arc::new(RecordingSlot::default());
        let Taken::Recording(recording) = slot.take(|| Some(marked(1))) else {
            panic!()
        };
        let outcome = slot.write(scratch("panicked"), recording, panicking);
        assert!(matches!(outcome.blocking_recv(), Ok(Written::Kept(_))));
        assert!(matches!(slot.take(|| None), Taken::Recording(kept) if events(&kept) == 1));
    }
}
