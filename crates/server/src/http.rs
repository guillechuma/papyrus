//! The HTTP/1.1 a home base speaks: what its devices and `curl` need, on plain threads.
//!
//! Each connection has a thread of its own, and one that falls silent in the middle of a
//! request is closed, so a device that goes away during an upload holds up nobody else.

use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a connection may say nothing, or take nothing, before it is closed.
pub const SILENCE: Duration = Duration::from_secs(30);
/// Connections at once; one more is told to come back.
const MOST: usize = 64;
const MAX_LINE: u64 = 16 << 10;
const MAX_HEADERS: usize = 100;

/// Who may call, and what they are told.
pub trait Service: Send + Sync + 'static {
    /// Asked before anything of a request is acted on.
    fn admits(&self, peer: IpAddr) -> bool;
    fn answer(&self, req: &mut Request) -> Response;
}

/// A request. Reading it reads its body, which fails if it doesn't arrive whole.
pub struct Request<'a> {
    pub method: String,
    pub url: String,
    headers: Vec<(String, String)>,
    from: &'a mut BufReader<TcpStream>,
    left: Left,
}

/// What of a body is still to come.
enum Left {
    Nothing,
    Bytes(u64),
    /// So much of this chunk (`None` before the first), then more chunks.
    Chunk(Option<u64>),
}

impl Request<'_> {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

impl Read for Request<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Left::Chunk(at @ (None | Some(0))) = self.left {
            if at.is_some() {
                line(self.from)?; // the end of the chunk before
            }
            let size = line(self.from)?;
            let size = u64::from_str_radix(size.split(';').next().unwrap_or_default().trim(), 16).map_err(|_| malformed("a chunk without its size"))?;
            self.left = if size > 0 { Left::Chunk(Some(size)) } else { Left::Nothing };
            if size == 0 {
                while !line(self.from)?.is_empty() {}
            }
        }
        let (Left::Bytes(left) | Left::Chunk(Some(left))) = &mut self.left else { return Ok(0) };
        if *left == 0 {
            return Ok(0);
        }
        let n = self.from.by_ref().take(*left).read(buf)?;
        if n == 0 {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        *left -= n as u64;
        Ok(n)
    }
}

pub struct Response {
    status: u16,
    headers: Vec<(&'static str, String)>,
    content: Content,
}

enum Content {
    Bytes(Vec<u8>),
    File(File),
}

impl Response {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Response {
        Response { status, headers: Vec::new(), content: Content::Bytes(body.into()) }
    }

    pub fn file(file: File) -> Response {
        Response { status: 200, headers: Vec::new(), content: Content::File(file) }
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Response {
        self.headers.push((name, value.into()));
        self
    }

    fn send(self, to: &TcpStream, keep: bool) -> io::Result<()> {
        let mut w = BufWriter::new(to);
        let reason = match self.status {
            200 => "OK",
            304 => "Not Modified",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            413 => "Content Too Large",
            503 => "Service Unavailable",
            _ => "Error",
        };
        write!(w, "HTTP/1.1 {} {reason}\r\n", self.status)?;
        for (n, v) in &self.headers {
            write!(w, "{n}: {v}\r\n")?;
        }
        if !keep {
            w.write_all(b"Connection: close\r\n")?;
        }
        let len = match &self.content {
            Content::Bytes(b) => b.len() as u64,
            Content::File(f) => f.metadata()?.len(),
        };
        // A 304 has no body, and so no length.
        if self.status != 304 {
            write!(w, "Content-Length: {len}\r\n")?;
        }
        w.write_all(b"\r\n")?;
        match self.content {
            Content::Bytes(b) => w.write_all(&b)?,
            Content::File(f) => {
                if io::copy(&mut f.take(len), &mut w)? < len {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
            }
        }
        w.flush()
    }
}

/// A server answering requests on threads of its own until it is stopped.
pub struct Listener {
    addr: SocketAddr,
    stopping: Arc<AtomicBool>,
    accepting: JoinHandle<()>,
}

impl Listener {
    pub fn start(on: SocketAddr, silence: Duration, service: Arc<impl Service>) -> io::Result<Listener> {
        let listener = TcpListener::bind(on)?;
        let addr = listener.local_addr()?;
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let accepting = std::thread::Builder::new().name("papyrus-http".into()).spawn(move || {
            let open = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else {
                    // Out of files, say: that passes, and must not spin meanwhile.
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let _ = stream.set_read_timeout(Some(silence));
                let _ = stream.set_write_timeout(Some(silence));
                let _ = stream.set_nodelay(true);
                let place = Place::take(&open);
                if open.load(Ordering::SeqCst) > MOST {
                    let _ = Response::new(503, "Too many connections").send(&stream, false);
                    continue;
                }
                let (service, stop) = (service.clone(), stop.clone());
                let _ = std::thread::Builder::new().name("papyrus-http-conn".into()).spawn(move || {
                    let _place = place;
                    // A connection that breaks off is the other side's affair.
                    let _ = converse(&stream, &*service, &stop);
                });
            }
        })?;
        Ok(Listener { addr, stopping, accepting })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Wait for as long as it runs.
    pub fn wait(self) {
        let _ = self.accepting.join();
    }

    /// Take no more requests.
    pub fn stop(self) {
        self.stopping.store(true, Ordering::SeqCst);
        // Wake it from waiting for the next connection.
        let _ = TcpStream::connect(self.addr);
        let _ = self.accepting.join();
    }
}

/// One of the [`MOST`] connections, given back when dropped (a panic included).
struct Place(Arc<AtomicUsize>);

impl Place {
    fn take(open: &Arc<AtomicUsize>) -> Place {
        open.fetch_add(1, Ordering::SeqCst);
        Place(open.clone())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Answer a connection's requests one after another.
fn converse(stream: &TcpStream, service: &impl Service, stopping: &AtomicBool) -> io::Result<()> {
    if !service.admits(stream.peer_addr()?.ip()) {
        Response::new(403, "Not one of this library's devices").send(stream, false)?;
        return linger(stream);
    }
    let mut from = BufReader::new(stream.try_clone()?);
    loop {
        let mut req = match head(&mut from) {
            Ok(Some(req)) => req,
            Ok(None) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::InvalidData => {
                Response::new(400, format!("Not a request: {e}")).send(stream, false)?;
                return linger(stream);
            }
            Err(e) => return Err(e),
        };
        if stopping.load(Ordering::SeqCst) {
            return Ok(());
        }
        if req.header("Expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
            (&mut &*stream).write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let asked_to_close = req.header("Connection").is_some_and(|v| v.eq_ignore_ascii_case("close"));
        let res = service.answer(&mut req);
        // A device sends all of a file before it looks at the answer, so what is left of a
        // refused one is taken in too.
        let whole = io::copy(&mut req, &mut io::sink()).is_ok();
        let keep = whole && !asked_to_close && !stopping.load(Ordering::SeqCst);
        res.send(stream, keep)?;
        if !keep {
            return Ok(());
        }
    }
}

/// Close a connection whose request was not read: closing at once would lose the answer. Brief,
/// since anyone on the network may ask for it.
fn linger(stream: &TcpStream) -> io::Result<()> {
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    let started = Instant::now();
    let mut buf = [0u8; 4096];
    while started.elapsed() < Duration::from_secs(2) && (&mut &*stream).read(&mut buf)? > 0 {}
    Ok(())
}

fn malformed(what: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, what)
}

/// A line without its end.
fn line(from: &mut BufReader<TcpStream>) -> io::Result<String> {
    let mut buf = Vec::new();
    from.by_ref().take(MAX_LINE).read_until(b'\n', &mut buf)?;
    if buf.pop() != Some(b'\n') {
        return Err(if buf.len() as u64 + 1 >= MAX_LINE { malformed("a line too long") } else { ErrorKind::UnexpectedEof.into() });
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    String::from_utf8(buf).map_err(|_| malformed("a line that is not text"))
}

/// The next request, up to its body; `None` once the other side is done.
fn head(from: &mut BufReader<TcpStream>) -> io::Result<Option<Request<'_>>> {
    if from.fill_buf()?.is_empty() {
        return Ok(None);
    }
    let first = line(from)?;
    let mut parts = first.split(' ');
    let (Some(method), Some(url), Some("HTTP/1.1"), None) = (parts.next(), parts.next(), parts.next(), parts.next()) else {
        return Err(malformed("its first line"));
    };
    let mut headers = Vec::new();
    loop {
        let l = line(from)?;
        if l.is_empty() {
            break;
        }
        if headers.len() == MAX_HEADERS {
            return Err(malformed("too many headers"));
        }
        let (n, v) = l.split_once(':').ok_or_else(|| malformed("a header without a colon"))?;
        headers.push((n.to_string(), v.trim().to_string()));
    }
    let mut req = Request { method: method.into(), url: url.into(), headers, from, left: Left::Nothing };
    let left = match (req.header("Transfer-Encoding"), req.header("Content-Length")) {
        (Some(t), None) if t.eq_ignore_ascii_case("chunked") => Left::Chunk(None),
        (Some(_), _) => return Err(malformed("an encoding this home base doesn't read")),
        (None, Some(n)) => Left::Bytes(n.parse().map_err(|_| malformed("a length that is not a number"))?),
        (None, None) => Left::Nothing,
    };
    req.left = left;
    Ok(Some(req))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Says back what it was sent.
    struct Echo;

    impl Service for Echo {
        fn admits(&self, _: IpAddr) -> bool {
            true
        }

        fn answer(&self, req: &mut Request) -> Response {
            if req.url == "/refuse" {
                return Response::new(404, "no");
            }
            let mut body = String::new();
            match req.read_to_string(&mut body) {
                Ok(_) => Response::new(200, format!("{} {} {body}", req.method, req.url)),
                Err(e) => Response::new(400, format!("{:?}", e.kind())),
            }
        }
    }

    struct Closed;

    impl Service for Closed {
        fn admits(&self, _: IpAddr) -> bool {
            false
        }

        fn answer(&self, _: &mut Request) -> Response {
            unreachable!("nobody is let in")
        }
    }

    fn start(service: impl Service) -> Listener {
        Listener::start("127.0.0.1:0".parse().unwrap(), Duration::from_millis(300), Arc::new(service)).unwrap()
    }

    /// Everything the server says to `sent` until it closes the connection.
    fn say(l: &Listener, sent: &str) -> String {
        let mut c = TcpStream::connect(l.addr()).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(sent.as_bytes()).unwrap();
        let mut all = String::new();
        c.read_to_string(&mut all).unwrap();
        all
    }

    #[test]
    fn requests_follow_one_another_on_a_connection() {
        let l = start(Echo);
        let all = say(
            &l,
            "POST /a HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello\
             POST /refuse HTTP/1.1\r\nContent-Length: 6\r\n\r\nunread\
             PUT /b HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\nTrailer: t\r\n\r\n\
             GET /c HTTP/1.1\r\nconnection: close\r\n\r\nGET /never HTTP/1.1\r\n\r\n",
        );
        let at: Vec<Option<usize>> = ["POST /a hello", "404 Not Found", "PUT /b abcde", "GET /c "].iter().map(|s| all.find(s)).collect();
        assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{all}");
        assert!(!all.contains("never"), "nothing after a close: {all}");
        l.stop();
    }

    #[test]
    fn a_silent_connection_is_closed_and_a_short_body_is_an_error() {
        let l = start(Echo);
        let started = Instant::now();
        // The body stops half way, with the connection still open.
        assert!(say(&l, "POST /a HTTP/1.1\r\nContent-Length: 50\r\n\r\nhalf").starts_with("HTTP/1.1 400"));
        assert!(started.elapsed() < Duration::from_secs(5));
        l.stop();
    }

    #[test]
    fn nonsense_and_strangers_are_turned_away_with_an_answer() {
        let l = start(Echo);
        for bad in ["hello\r\n\r\n", "GET / HTTP/1.1\r\nno colon\r\n\r\n", "POST / HTTP/1.1\r\nContent-Length: x\r\n\r\n", "POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n"] {
            assert!(say(&l, bad).starts_with("HTTP/1.1 400"), "{bad:?}");
        }
        l.stop();
        let l = start(Closed);
        assert!(say(&l, "POST /v1/ops HTTP/1.1\r\nContent-Length: 100000\r\n\r\nsome").starts_with("HTTP/1.1 403"));
        l.stop();
    }
}
