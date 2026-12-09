//! Control channel (`--control`): a thread accepts TCP connections one after another, reads one
//! request per line and passes it to the main thread as a [`ControlEvent`]; it writes the response
//! back as soon as the command has been executed there (`docs/viewer-control.md`).
//!
//! The channel knows no event loop: the host chooses the path to its main thread ([`ControlSink`]). The window programs
//! pass the `winit` `EventLoopProxy` (`crate::window`); an embedding host without an event loop of its own takes the
//! commands from a [`channel`] and is woken for each one.

use std::io::{self, BufReader, BufWriter};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use opennml_control::{
    Command, LineRead, MAX_REQUEST_LINE, Request, Response, VIEWER_GONE, parse_request, read_line,
    write_line,
};

/// A command for the main thread and the return path for its response.
#[derive(Debug)]
pub struct ControlEvent {
    pub request: Request,
    pub reply: mpsc::Sender<Response>,
}

/// The main thread no longer accepts commands (event loop ended).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

/// Path to the main thread: in the window programs the `EventLoopProxy` (wakes the event loop even while it is
/// waiting, `crate::window`), in an embedding host a [`channel`], in tests a plain `mpsc::Sender`.
pub trait ControlSink: Send + 'static {
    fn send(&self, event: ControlEvent) -> Result<(), Closed>;
}

impl ControlSink for mpsc::Sender<ControlEvent> {
    fn send(&self, event: ControlEvent) -> Result<(), Closed> {
        mpsc::Sender::send(self, event).map_err(|_| Closed)
    }
}

/// Path to a host that polls a receiver in its own frame loop: [`ControlSink`] of a [`channel`].
pub struct WakingSender {
    tx: mpsc::Sender<ControlEvent>,
    wake: Box<dyn Fn() + Send>,
}

impl ControlSink for WakingSender {
    fn send(&self, event: ControlEvent) -> Result<(), Closed> {
        self.tx.send(event).map_err(|_| Closed)?;
        (self.wake)();
        Ok(())
    }
}

/// Control channel into a host without an event loop of its own: the host takes the commands from the receiver in its
/// frame loop (`try_recv`) and answers each on its `reply`. `wake` runs in the control thread after each command has
/// been passed on (for example a repaint request of the host's window toolkit), so a waiting host draws its next frame.
/// When the receiver is gone, the client gets the error of a vanished main thread.
pub fn channel(wake: impl Fn() + Send + 'static) -> (WakingSender, mpsc::Receiver<ControlEvent>) {
    let (tx, rx) = mpsc::channel();
    let sink = WakingSender {
        tx,
        wake: Box::new(wake),
    };
    (sink, rx)
}

/// Running control channel.
pub struct ControlServer {
    addr: SocketAddr,
    /// Reports that the response to `quit` has been written.
    quit_written: mpsc::Receiver<()>,
    /// Number of responses to the host's commands written so far.
    written: Arc<Written>,
}

/// Counter of the responses to commands passed to the host that the control thread has written (or failed to write),
/// for [`ControlServer::wait_written`]; the responses the thread gives itself (unreadable lines) do not count.
#[derive(Default)]
struct Written {
    count: Mutex<u64>,
    changed: Condvar,
}

impl Written {
    fn add(&self) {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.changed.notify_all();
    }
}

/// Binds `addr` and starts the control thread. An error while binding aborts the start.
pub fn start(addr: SocketAddr, sink: impl ControlSink) -> io::Result<ControlServer> {
    let listener = TcpListener::bind(addr)?;
    let addr = listener.local_addr()?;
    let (quit_tx, quit_written) = mpsc::channel();
    let written = Arc::new(Written::default());
    let counter = Arc::clone(&written);
    thread::Builder::new()
        .name("control-channel".into())
        .spawn(move || serve(listener, sink, quit_tx, &counter))?;
    Ok(ControlServer {
        addr,
        quit_written,
        written,
    })
}

impl ControlServer {
    /// Actual address (for port 0, the port chosen by the operating system).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Waits at most `timeout` until the response to `quit` has been written (otherwise the
    /// process would end before it reaches the client).
    pub fn wait_quit_written(&self, timeout: Duration) -> bool {
        self.quit_written.recv_timeout(timeout).is_ok()
    }

    /// Waits at most `timeout` until the control thread has written the responses to at least `count` commands the
    /// host answered since the start. A host that answered `count` commands and ends on one of them (not `quit`)
    /// lets the last response go out.
    pub fn wait_written(&self, count: u64, timeout: Duration) -> bool {
        let guard = self.written.count.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .written
            .changed
            .wait_timeout_while(guard, timeout, |written| *written < count)
            .unwrap_or_else(|e| e.into_inner());
        *guard >= count
    }
}

/// Accepts connections one after another (others wait in the backlog) until the main thread is gone.
fn serve(
    listener: TcpListener,
    sink: impl ControlSink,
    quit_tx: mpsc::Sender<()>,
    written: &Written,
) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                if !serve_connection(stream, &sink, &quit_tx, written) {
                    return;
                }
            }
            Err(e) => {
                log::warn!("Control channel: connection not accepted: {e}");
                // Persistent errors (e.g. no handles left) must not loop endlessly.
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

/// Serves a connection until its end; `false` if the main thread no longer
/// responds (then the control channel has ended as well).
fn serve_connection(
    stream: TcpStream,
    sink: &impl ControlSink,
    quit_tx: &mpsc::Sender<()>,
    written: &Written,
) -> bool {
    let Ok(read_half) = stream.try_clone() else {
        return true;
    };
    let mut reader = BufReader::new(read_half);
    let mut writer = BufWriter::new(stream);
    loop {
        let response = match read_line(&mut reader, MAX_REQUEST_LINE) {
            Ok(LineRead::Eof) | Err(_) => return true,
            Ok(LineRead::TooLong) => Response::error(
                0,
                format!("request longer than {MAX_REQUEST_LINE} bytes, discarded"),
            ),
            Ok(LineRead::Line(line)) => match parse_request(&line) {
                Err(response) => response,
                Ok(request) => {
                    let (id, quit) = (request.id, request.command == Command::Quit);
                    let (reply, answer) = mpsc::channel();
                    let response = match sink.send(ControlEvent { request, reply }) {
                        Ok(()) => answer.recv().ok(),
                        Err(Closed) => None,
                    };
                    let Some(response) = response else {
                        let _ = write_line(&mut writer, &Response::error(id, VIEWER_GONE));
                        return false;
                    };
                    let ok = write_line(&mut writer, &response).is_ok();
                    written.add();
                    if quit {
                        let _ = quit_tx.send(());
                    }
                    if !ok {
                        return true;
                    }
                    continue;
                }
            },
        };
        if write_line(&mut writer, &response).is_err() {
            return true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennml_control::Outcome;
    use std::io::{BufRead, Write};

    fn start_test() -> (ControlServer, mpsc::Receiver<ControlEvent>) {
        let (tx, rx) = mpsc::channel();
        let server = start("127.0.0.1:0".parse().unwrap(), tx).unwrap();
        (server, rx)
    }

    struct Client {
        reader: BufReader<TcpStream>,
        writer: TcpStream,
    }

    impl Client {
        fn connect(addr: SocketAddr) -> Self {
            let writer = TcpStream::connect(addr).unwrap();
            writer
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            Self {
                reader: BufReader::new(writer.try_clone().unwrap()),
                writer,
            }
        }

        fn send(&mut self, line: &[u8]) {
            self.writer.write_all(line).unwrap();
            self.writer.write_all(b"\n").unwrap();
        }

        /// Next response; `None` if the connection is closed.
        fn receive(&mut self) -> Option<Response> {
            let mut line = String::new();
            match self.reader.read_line(&mut line).unwrap() {
                0 => None,
                _ => Some(serde_json::from_str(&line).unwrap()),
            }
        }
    }

    /// Main thread: accepts a command and answers with `ok: <command name>`.
    fn answer(rx: &mpsc::Receiver<ControlEvent>) -> Command {
        let event = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let name = serde_json::to_value(&event.request.command).unwrap()["cmd"].clone();
        event
            .reply
            .send(Response::ok(event.request.id, name))
            .unwrap();
        event.request.command
    }

    fn error_text(response: &Response) -> &str {
        match &response.outcome {
            Outcome::Error(message) => message,
            Outcome::Ok(value) => panic!("expected an error, not {value}"),
        }
    }

    #[test]
    fn requests_are_answered_after_the_main_thread_ran_them() {
        let (server, rx) = start_test();
        let mut client = Client::connect(server.addr());
        client.send(br#"{"id":1,"cmd":"state"}"#);
        assert_eq!(answer(&rx), Command::State);
        assert_eq!(
            client.receive(),
            Some(Response::ok(1, "state")),
            "response carries the ID of the request"
        );
        client.send(br#"{"id":2,"cmd":"pause"}"#);
        assert_eq!(answer(&rx), Command::Pause);
        assert_eq!(client.receive(), Some(Response::ok(2, "pause")));
    }

    #[test]
    fn unreadable_requests_are_answered_by_the_thread_itself() {
        let (server, rx) = start_test();
        let mut client = Client::connect(server.addr());
        client.send(b"not json");
        let response = client.receive().unwrap();
        assert_eq!(response.id, 0);
        assert!(error_text(&response).contains("not readable"));
        client.send(br#"{"id":5,"cmd":"fly"}"#);
        let response = client.receive().unwrap();
        assert_eq!(response.id, 5);
        assert!(error_text(&response).contains("not readable"));
        assert!(rx.try_recv().is_err(), "nothing to the main thread");
    }

    #[test]
    fn overlong_lines_are_rejected_and_the_connection_stays_usable() {
        let (server, rx) = start_test();
        let mut client = Client::connect(server.addr());
        let writer = client.writer.try_clone().unwrap();
        // Write in a separate thread: 1 MiB does not fit into every socket buffer.
        let sender = thread::spawn(move || {
            let mut writer = writer;
            writer.write_all(&vec![b'x'; MAX_REQUEST_LINE + 1]).unwrap();
            writer
                .write_all(b"\n{\"id\":3,\"cmd\":\"hello\"}\n")
                .unwrap();
        });
        let response = client.receive().unwrap();
        assert!(error_text(&response).contains("longer than 1048576 bytes"));
        assert_eq!(answer(&rx), Command::Hello);
        assert_eq!(client.receive(), Some(Response::ok(3, "hello")));
        sender.join().unwrap();
    }

    #[test]
    fn a_vanished_main_thread_gives_an_error_and_ends_the_connection() {
        let (server, rx) = start_test();
        let mut client = Client::connect(server.addr());
        // Command accepted but never answered (event loop ended).
        client.send(br#"{"id":4,"cmd":"state"}"#);
        drop(rx.recv_timeout(Duration::from_secs(5)).unwrap());
        let response = client.receive().unwrap();
        assert_eq!(response.id, 4);
        assert_eq!(error_text(&response), "Viewer terminated");
        assert_eq!(client.receive(), None, "connection closed");
        // Main thread gone entirely: the same for a new connection.
        let (server, rx) = start_test();
        drop(rx);
        let mut client = Client::connect(server.addr());
        client.send(br#"{"id":6,"cmd":"hello"}"#);
        assert_eq!(error_text(&client.receive().unwrap()), "Viewer terminated");
        assert_eq!(client.receive(), None);
    }

    #[test]
    fn connections_are_served_one_after_another() {
        let (server, rx) = start_test();
        let mut first = Client::connect(server.addr());
        first.send(br#"{"id":1,"cmd":"state"}"#);
        assert_eq!(answer(&rx), Command::State);
        assert_eq!(first.receive(), Some(Response::ok(1, "state")));
        // The second connection waits until the first one is closed.
        let mut second = Client::connect(server.addr());
        second.send(br#"{"id":2,"cmd":"state"}"#);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        drop(first);
        assert_eq!(answer(&rx), Command::State);
        assert_eq!(second.receive(), Some(Response::ok(2, "state")));
    }

    /// An embedding host without an event loop of its own (`opennml-game` and the viewer use the `EventLoopProxy`)
    /// takes the commands from a channel and is woken for each one, for example to draw a frame.
    #[test]
    fn a_waking_channel_delivers_commands_and_wakes_the_host() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&woken);
        let (sink, rx) = channel(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let server = start("127.0.0.1:0".parse().unwrap(), sink).unwrap();
        let mut client = Client::connect(server.addr());
        client.send(br#"{"id":1,"cmd":"state"}"#);
        assert_eq!(answer(&rx), Command::State);
        assert_eq!(client.receive(), Some(Response::ok(1, "state")));
        assert_eq!(woken.load(Ordering::SeqCst), 1, "woken once per command");
        // The host is gone: no wake, the error of a vanished main thread.
        drop(rx);
        client.send(br#"{"id":2,"cmd":"state"}"#);
        assert_eq!(error_text(&client.receive().unwrap()), "Viewer terminated");
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    /// A host that ends on a command other than `quit` (the editor's `editor_close`) waits until as many responses
    /// are written as it has answered.
    #[test]
    fn the_host_can_wait_until_its_responses_are_written() {
        let (server, rx) = start_test();
        assert!(server.wait_written(0, Duration::ZERO));
        assert!(!server.wait_written(1, Duration::from_millis(10)));
        let mut client = Client::connect(server.addr());
        // The thread's own answer to an unreadable line does not count.
        client.send(b"not json");
        assert_eq!(client.receive().unwrap().id, 0);
        assert!(!server.wait_written(1, Duration::from_millis(10)));
        client.send(br#"{"id":1,"cmd":"editor_close"}"#);
        assert_eq!(answer(&rx), Command::EditorClose);
        assert!(server.wait_written(1, Duration::from_secs(5)));
        assert_eq!(client.receive(), Some(Response::ok(1, "editor_close")));
        assert!(!server.wait_written(2, Duration::from_millis(10)));
    }

    #[test]
    fn quit_reports_when_its_answer_is_written() {
        let (server, rx) = start_test();
        let mut client = Client::connect(server.addr());
        assert!(!server.wait_quit_written(Duration::from_millis(10)));
        client.send(br#"{"id":9,"cmd":"quit"}"#);
        assert_eq!(answer(&rx), Command::Quit);
        assert_eq!(client.receive(), Some(Response::ok(9, "quit")));
        assert!(server.wait_quit_written(Duration::from_secs(5)));
    }
}
