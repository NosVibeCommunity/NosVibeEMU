//! The password prompt of `server account create` on a pseudo-terminal (`docs/spec/connection/sessions.md` §8): echo
//! is off before the prompt is printed, the line is read from the terminal given (standard input's), the settings come
//! back however the read ends, and Ctrl-C cannot leave the terminal without echo.

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{InputModes, LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcsetattr};
use server::commands::{PASSWORD_PROMPT, read_hidden_line};
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::sync::mpsc;
use std::thread;

/// A pseudo-terminal: the master is the keyboard and the screen, the slave the program's terminal.
fn pty() -> (File, File) {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("a pseudo-terminal");
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    (File::from(master), slave)
}

/// The prompt's output: records whether the terminal echoed at each write, and tells the keyboard when the prompt is
/// out.
struct Probe {
    terminal: File,
    echo_at_writes: Vec<bool>,
    written: Vec<u8>,
    prompted: mpsc::Sender<()>,
}

impl Write for Probe {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let echo = tcgetattr(&self.terminal)?.local_modes.contains(LocalModes::ECHO);
        self.echo_at_writes.push(echo);
        self.written.extend_from_slice(bytes);
        let _ = self.prompted.send(());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the prompt returned, and its probe.
type Outcome = (std::io::Result<String>, Probe);

/// Runs the prompt on the slave in a thread; `typed` is what the keyboard types once the prompt is out.
fn prompt_and_type(typed: &[u8]) -> (Outcome, File, File, Termios) {
    let (mut master, slave) = pty();
    let before = tcgetattr(&slave).unwrap();
    assert!(before.local_modes.contains(LocalModes::ECHO));
    let (prompted, prompt_out) = mpsc::channel();
    let probe = Probe {
        terminal: slave.try_clone().unwrap(),
        echo_at_writes: Vec::new(),
        written: Vec::new(),
        prompted,
    };
    let terminal = slave.try_clone().unwrap();
    let reader = thread::spawn(move || {
        let mut probe = probe;
        let mut input = &terminal;
        let read = read_hidden_line(&terminal, &mut input, &mut probe, PASSWORD_PROMPT);
        (read, probe)
    });
    prompt_out.recv().unwrap();
    master.write_all(typed).unwrap();
    let outcome = reader.join().unwrap();
    (outcome, master, slave, before)
}

/// Everything the screen shows up to a marker the program writes after the prompt returned.
fn screen(master: &mut File, slave: &mut File) -> String {
    slave.write_all(b"MARKER\n").unwrap();
    let mut shown = Vec::new();
    let mut chunk = [0; 256];
    while !shown.windows(6).any(|w| w == b"MARKER") {
        let n = master.read(&mut chunk).unwrap();
        assert_ne!(n, 0);
        shown.extend_from_slice(&chunk[..n]);
    }
    String::from_utf8_lossy(&shown).into_owned()
}

fn assert_restored(slave: &File, before: &Termios) {
    let after = tcgetattr(slave).unwrap();
    assert_eq!(after.local_modes, before.local_modes);
    assert_eq!(
        after.special_codes[SpecialCodeIndex::VEOL],
        before.special_codes[SpecialCodeIndex::VEOL]
    );
}

#[test]
fn echo_is_off_before_the_prompt_and_the_line_is_not_shown() {
    let ((read, probe), mut master, mut slave, before) = prompt_and_type(b"s3cret\n");
    assert_eq!(read.unwrap(), "s3cret\n");
    // The prompt went out with echo already off; the line end after it with the settings back.
    assert_eq!(probe.written, format!("{PASSWORD_PROMPT}\n").as_bytes());
    assert_eq!(probe.echo_at_writes.first(), Some(&false));
    assert_eq!(probe.echo_at_writes.last(), Some(&true));
    assert_restored(&slave, &before);
    let shown = screen(&mut master, &mut slave);
    assert!(!shown.contains("s3cret"), "{shown:?}");
}

#[test]
fn line_editing_still_works() {
    // Backspace (DEL) erases in the terminal's line mode, as on a normal prompt.
    let ((read, _), _master, slave, before) = prompt_and_type(b"s3cx\x7fret\n");
    assert_eq!(read.unwrap(), "s3cret\n");
    assert_restored(&slave, &before);
}

#[test]
fn ctrl_c_interrupts_the_read_and_restores_the_terminal() {
    let ((read, _), mut master, mut slave, before) = prompt_and_type(b"s3c\x03");
    assert_eq!(read.unwrap_err().kind(), ErrorKind::Interrupted);
    assert_restored(&slave, &before);
    let shown = screen(&mut master, &mut slave);
    assert!(!shown.contains("s3c"), "{shown:?}");
}

#[test]
fn the_end_of_input_before_a_line_end_is_an_error() {
    // Ctrl-D on an empty line ends the input.
    let ((read, _), _master, slave, before) = prompt_and_type(b"\x04");
    assert_eq!(read.unwrap_err().kind(), ErrorKind::UnexpectedEof);
    assert_restored(&slave, &before);
}

/// Council round 1 of Phase 2: on a terminal in line mode, Ctrl-D after some input ends the record without a line end;
/// the prompt took those bytes as part of a longer line and read again, blocking with echo still off. A record ended
/// by Ctrl-D is refused at once, and the terminal comes back.
#[test]
fn ctrl_d_after_partial_input_refuses_the_line_without_reading_again() {
    let (mut master, slave) = pty();
    let before = tcgetattr(&slave).unwrap();
    let (prompted, prompt_out) = mpsc::channel();
    let probe = Probe {
        terminal: slave.try_clone().unwrap(),
        echo_at_writes: Vec::new(),
        written: Vec::new(),
        prompted,
    };
    let terminal = slave.try_clone().unwrap();
    let (done, outcome) = mpsc::channel();
    let reader = thread::spawn(move || {
        let mut probe = probe;
        let mut input = &terminal;
        let read = read_hidden_line(&terminal, &mut input, &mut probe, PASSWORD_PROMPT);
        let _ = done.send(read.map_err(|e| e.kind()));
    });
    prompt_out.recv().unwrap();
    master.write_all(b"s3c\x04").unwrap();
    let read = match outcome.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(read) => read,
        Err(_) => {
            // Unblock the reader so the test ends, then fail.
            master.write_all(b"\x04").unwrap();
            reader.join().unwrap();
            panic!("the prompt read again after Ctrl-D");
        }
    };
    reader.join().unwrap();
    assert_eq!(read, Err(ErrorKind::UnexpectedEof));
    assert_restored(&slave, &before);

    // A long line split across reads is still read whole.
    let long = "p".repeat(600);
    let ((read, _), _master, slave, before) = prompt_and_type(format!("{long}\n").as_bytes());
    assert_eq!(read.unwrap(), format!("{long}\n"));
    assert_restored(&slave, &before);
}

/// A terminal a program left raw (`cfmakeraw`: no line mode, no carriage-return translation): Enter sends `\r`, which
/// still ends the line.
#[test]
fn a_raw_terminal_ends_the_line_on_a_carriage_return() {
    let (mut master, slave) = pty();
    let mut raw = tcgetattr(&slave).unwrap();
    raw.make_raw();
    raw.special_codes[SpecialCodeIndex::VMIN] = 1;
    raw.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(&slave, OptionalActions::Now, &raw).unwrap();
    let before = tcgetattr(&slave).unwrap();
    assert!(!before.input_modes.contains(InputModes::ICRNL));
    let (prompted, prompt_out) = mpsc::channel();
    let probe = Probe {
        terminal: slave.try_clone().unwrap(),
        echo_at_writes: Vec::new(),
        written: Vec::new(),
        prompted,
    };
    let terminal = slave.try_clone().unwrap();
    let reader = thread::spawn(move || {
        let mut probe = probe;
        let mut input = &terminal;
        read_hidden_line(&terminal, &mut input, &mut probe, PASSWORD_PROMPT).map_err(|e| e.kind())
    });
    prompt_out.recv().unwrap();
    master.write_all(b"secret\r").unwrap();
    assert_eq!(reader.join().unwrap().as_deref(), Ok("secret\n"));
    assert_restored(&slave, &before);
}

/// Council round 2 of Phase 2: the prompt assumed the terminal was in line mode; on one in character mode (`ICANON`
/// off, as a program left it), a read returned the first keys typed, which looked like a Ctrl-D, and a valid password
/// was refused. Line mode is on for the read, and the terminal's own mode comes back after it.
#[test]
fn a_terminal_in_character_mode_still_reads_a_whole_line() {
    let (mut master, slave) = pty();
    let mut raw = tcgetattr(&slave).unwrap();
    raw.local_modes.remove(LocalModes::ICANON);
    raw.special_codes[SpecialCodeIndex::VMIN] = 1;
    raw.special_codes[SpecialCodeIndex::VTIME] = 0;
    tcsetattr(&slave, OptionalActions::Now, &raw).unwrap();
    let before = tcgetattr(&slave).unwrap();
    let (prompted, prompt_out) = mpsc::channel();
    let probe = Probe {
        terminal: slave.try_clone().unwrap(),
        echo_at_writes: Vec::new(),
        written: Vec::new(),
        prompted,
    };
    let terminal = slave.try_clone().unwrap();
    let reader = thread::spawn(move || {
        let mut probe = probe;
        let mut input = &terminal;
        read_hidden_line(&terminal, &mut input, &mut probe, PASSWORD_PROMPT).map_err(|e| e.kind())
    });
    prompt_out.recv().unwrap();
    // Typed in two goes: a read in character mode returns the first one alone.
    master.write_all(b"s3c").unwrap();
    thread::sleep(std::time::Duration::from_millis(100));
    master.write_all(b"ret\n").unwrap();
    assert_eq!(reader.join().unwrap().as_deref(), Ok("s3cret\n"));
    assert_restored(&slave, &before);
    assert!(!tcgetattr(&slave).unwrap().local_modes.contains(LocalModes::ICANON));
}
