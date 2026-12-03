//! The password prompt of `server account create` on a pseudo-terminal (`docs/spec/connection/sessions.md` §8): echo
//! is off before the prompt is printed, the line is read from the terminal given (standard input's), the settings come
//! back however the read ends, and Ctrl-C cannot leave the terminal without echo.

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, SpecialCodeIndex, Termios, tcgetattr};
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
