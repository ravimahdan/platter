//! Other programs: started without a shell, and never waited for endlessly.

use std::io::{self, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Resource, Rlimit, Signal, getrlimit, setrlimit};

/// For questions that are answered at once, or not at all.
pub const SHORT: Duration = Duration::from_secs(5);
/// For work on one file.
pub const LONG: Duration = Duration::from_secs(60);

/// More than any picture or list that is asked for. The rest is thrown away.
const MOST: u64 = 256 << 20;

/// How many files could be open before `allow_many_files`.
static USUAL: OnceLock<Rlimit> = OnceLock::new();

/// Measuring and deleting keep many folders open at once, and the usual limit
/// is only 1024. Every process may raise its own.
pub fn allow_many_files() {
    let now = *USUAL.get_or_init(|| getrlimit(Resource::Nofile));
    let _ = setrlimit(Resource::Nofile, Rlimit { current: now.maximum, ..now });
}

/// Other programs get the limit they would have without us. Some that were
/// written long ago cannot cope with a higher one.
fn with_usual_limit(c: &mut Command) -> &mut Command {
    if let Some(&l) = USUAL.get() {
        // SAFETY: setrlimit only changes the new process, and may be called
        // between fork and exec.
        unsafe { c.pre_exec(move || setrlimit(Resource::Nofile, l).map_err(Into::into)) };
    }
    c
}

/// What a program wrote, and how it ended.
#[derive(Debug)]
pub struct Said {
    pub status: ExitStatus,
    pub out: Vec<u8>,
    pub err: String,
}

impl Said {
    /// Did it end without an error?
    pub fn ok(&self) -> bool {
        self.status.success()
    }

    /// What it wrote, as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.out).into_owned()
    }

    /// The last thing it complained about, or how it ended.
    pub fn why(&self) -> String {
        self.err
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .map_or_else(|| format!("It ended with {}.", self.status), str::to_string)
    }
}

/// Run a program and gather what it writes. After `limit` it is stopped,
/// together with everything it started, and the answer is
/// [`io::ErrorKind::TimedOut`].
pub fn run(c: &mut Command, limit: Duration) -> io::Result<Said> {
    go(c.process_group(0), None, limit)
}

/// The same, but away from the terminal this app may have been started from,
/// so that a password is asked for by the desktop and not there.
pub fn run_apart(c: &mut Command, limit: Duration) -> io::Result<Said> {
    // SAFETY: setsid only changes the new process, and may be called between
    // fork and exec.
    unsafe { c.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into)) };
    go(c, None, limit)
}

/// The same, with something to read for it: a password, which must not be on the
/// command line, where every program can see it.
pub fn tell_apart(c: &mut Command, what: &[u8], limit: Duration) -> io::Result<Said> {
    // SAFETY: as above.
    unsafe { c.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into)) };
    go(c, Some(what), limit)
}

fn go(c: &mut Command, tell: Option<&[u8]>, limit: Duration) -> io::Result<Said> {
    let until = Instant::now() + limit;
    let from = if tell.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = with_usual_limit(c).stdin(from).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let Some((mut to, what)) = child.stdin.take().zip(tell) {
        // So short that it fits into the pipe. It may not want to read it.
        let _ = to.write_all(what);
    }
    let (tx, rx) = mpsc::channel();
    let gather = |from: Option<Box<dyn Read + Send>>, first: bool, most: u64| {
        let tx = tx.clone();
        from.is_some_and(|mut from| {
            super::sync::spawn("program", move || {
                let mut b = Vec::new();
                let _ = (&mut from).take(most).read_to_end(&mut b);
                let _ = tx.send((first, b));
                // Or it would wait for ever for someone to read on.
                let _ = io::copy(&mut from, &mut io::sink());
            })
        })
    };
    let (o, e) = (child.stdout.take(), child.stderr.take());
    let ok = gather(o.map(|o| Box::new(o) as _), true, MOST) && gather(e.map(|e| Box::new(e) as _), false, 64 << 10);
    drop(tx);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    if ok {
        for _ in 0..2 {
            match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok((true, b)) => out = b,
                Ok((false, b)) => err = b,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(stopped(child)),
            }
        }
    }
    // It has closed both, so it ends any moment now.
    let mut pause = Duration::from_micros(200);
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= until || !ok {
            return Err(stopped(child));
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    };
    Ok(Said { status, out, err: String::from_utf8_lossy(&err).into_owned() })
}

fn stopped(child: Child) -> io::Error {
    end(child);
    log::warn!("a program took too long and was stopped");
    io::Error::new(io::ErrorKind::TimedOut, "It took too long and was stopped.")
}

/// Stop a program that leads a group of its own, with all it started, and wait
/// until it is gone. But not for ever: one that reads from a drive that no
/// longer answers cannot even be killed before the drive does.
pub fn end(mut child: Child) {
    let _ = signal(&child, Signal::KILL);
    let _ = child.kill();
    let until = Instant::now() + SHORT;
    while Instant::now() < until {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    leave(child);
}

/// Collect how a program ended whenever it does, so that no zombie is left.
pub fn leave(mut child: Child) {
    let _ = super::sync::spawn("child", move || drop(child.wait()));
}

/// Tell a program that leads a group of its own, and all it started.
pub fn signal(child: &Child, s: Signal) -> rustix::io::Result<()> {
    rustix::process::kill_process_group(Pid::from_child(child), s)
}

/// Start a program that works for this thread, in a group of its own. If this
/// app is gone before it has finished, it ends too: nobody wants its work then.
pub fn helper(c: &mut Command) -> io::Result<Child> {
    let us = rustix::process::getpid();
    // SAFETY: prctl and getppid only look at and change the new process, and
    // may be called between fork and exec.
    unsafe {
        c.pre_exec(move || {
            rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
            // Gone already, before it could be asked to tell?
            if rustix::process::getppid() == Some(us) { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) }
        })
    };
    with_usual_limit(c).process_group(0).spawn()
}

/// Run a program and look at what it writes while it does. `each` gets every
/// piece, and nothing now and then while there is none. `None` if `each` did not
/// want to go on. One that is silent for longer than `quiet` is stopped.
pub fn listen(c: &mut Command, quiet: Duration, mut each: impl FnMut(&[u8]) -> bool) -> io::Result<Option<ExitStatus>> {
    let mut child = helper(c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()))?;
    let (tx, rx) = mpsc::sync_channel(4);
    if let Some(mut out) = child.stdout.take() {
        let ok = super::sync::spawn("program", move || {
            let mut b = vec![0; 64 << 10];
            loop {
                match out.read(&mut b) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Ok(n) if n > 0 && tx.send(b[..n].to_vec()).is_ok() => {}
                    _ => break,
                }
            }
        });
        if !ok {
            end(child);
            return Err(io::ErrorKind::OutOfMemory.into());
        }
    }
    let mut heard = Instant::now();
    loop {
        let go_on = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(b) => {
                heard = Instant::now();
                each(&b)
            }
            Err(mpsc::RecvTimeoutError::Timeout) if heard.elapsed() > quiet => return Err(stopped(child)),
            Err(mpsc::RecvTimeoutError::Timeout) => each(&[]),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if !go_on {
            end(child);
            return Ok(None);
        }
    }
    // It writes no more, so it ends any moment now.
    let until = Instant::now() + SHORT;
    loop {
        if let Some(s) = child.try_wait()? {
            return Ok(Some(s));
        }
        if Instant::now() > until {
            return Err(stopped(child));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Start a program that goes on by itself, but look for a moment whether it
/// ends at once. `None` if it is still running.
pub fn begin(c: &mut Command, moment: Duration) -> io::Result<Option<ExitStatus>> {
    let c = with_usual_limit(c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = c.process_group(0).spawn()?;
    let (tx, rx) = mpsc::channel();
    let _ = super::sync::spawn("child", move || drop(child.wait().map(|s| tx.send(s))));
    Ok(rx.recv_timeout(moment).ok())
}

/// Start a program that goes on by itself.
pub fn detach(c: &mut Command) -> io::Result<()> {
    let c = with_usual_limit(c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    leave(c.process_group(0).spawn()?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(s: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", s]);
        c
    }

    #[test]
    fn programs_get_the_usual_limit() {
        allow_many_files();
        let (usual, now) = (USUAL.get().unwrap(), getrlimit(Resource::Nofile));
        assert_eq!(now.current, usual.maximum);
        let said = run(&mut sh("ulimit -Sn"), LONG).unwrap().text();
        let n = said.trim().parse().ok();
        assert_eq!(n, usual.current, "{said}");
    }

    #[test]
    fn gathers_both_and_how_it_ended() {
        let s = run(&mut sh("echo out; echo one >&2; echo two >&2; exit 3"), LONG).unwrap();
        assert_eq!((s.text().as_str(), s.why().as_str(), s.status.code(), s.ok()), ("out\n", "two", Some(3), false));
        // Much more than fits into a pipe, on both.
        let s = run(&mut sh("head -c 3000000 /dev/zero; head -c 3000000 /dev/zero >&2"), LONG).unwrap();
        assert_eq!((s.out.len(), s.err.len()), (3_000_000, 64 << 10));
        assert_eq!(run(&mut Command::new("no-such-program-here"), SHORT).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn looks_whether_it_ends_at_once() {
        let moment = Duration::from_millis(300);
        assert_eq!(begin(&mut sh("exit 4"), LONG).unwrap().and_then(|s| s.code()), Some(4));
        assert_eq!(begin(&mut sh("sleep 1"), moment).unwrap(), None);
        assert!(begin(&mut Command::new("no-such-program-here"), moment).is_err());
    }

    #[test]
    fn stops_what_hangs_with_all_it_started() {
        for apart in [false, true] {
            let t = Instant::now();
            // The second one keeps the pipe open after the first is gone.
            let mut c = sh("sleep 60 & sleep 60");
            let limit = Duration::from_millis(200);
            let r = if apart { run_apart(&mut c, limit) } else { run(&mut c, limit) };
            assert_eq!(r.unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(t.elapsed() < Duration::from_secs(10));
        }
    }

    #[test]
    fn listens_while_it_writes() {
        let mut got = Vec::new();
        let r = listen(&mut sh("echo a; sleep 0.3; head -c 1000000 /dev/zero; exit 3"), LONG, |b| {
            got.extend_from_slice(b);
            true
        });
        assert_eq!((r.unwrap().and_then(|s| s.code()), got.len()), (Some(3), 1_000_002));
        assert!(listen(&mut Command::new("no-such-program-here"), LONG, |_| true).is_err());
        // Silent for too long, or nobody wants to hear more: gone with all it
        // started, which says so itself.
        for wanted in [true, false] {
            let (t, mut pids) = (Instant::now(), String::new());
            let r = listen(&mut sh("sleep 60 & echo $! $$; sleep 60"), Duration::from_millis(300), |b| {
                pids.push_str(&String::from_utf8_lossy(b));
                wanted || pids.is_empty()
            });
            assert!(if wanted { r.unwrap_err().kind() == io::ErrorKind::TimedOut } else { r.unwrap().is_none() });
            assert!(t.elapsed() < Duration::from_secs(4), "it did not wait for the end");
            assert_eq!(pids.split_whitespace().count(), 2, "{pids}");
            for p in pids.split_whitespace() {
                let gone = |t: String| t.rsplit_once(") ").is_none_or(|t| t.1.starts_with('Z'));
                while !std::fs::read_to_string(format!("/proc/{p}/stat")).map_or(true, gone) {
                    assert!(t.elapsed() < Duration::from_secs(10), "{p} is still running");
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}
