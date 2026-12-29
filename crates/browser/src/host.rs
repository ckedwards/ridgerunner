//! A Ladybird host process and the socket to it: its messages read on a thread
//! of its own, which sleeps in `recvmsg` while pages are idle, and handed to
//! the UI over a channel.
//!
//! Adapted from zgx's `crates/zgx-desktop/src/native_host/ladybird/client.rs`
//! (MIT): the shared-memory mapping, the reader and the frame bookkeeping are
//! zgx's; the globals are gone, so an app can run more than one host.

use crate::protocol::{self, FromHost, Message};
use futures::channel::mpsc::UnboundedSender;
use std::{
    collections::{HashMap, VecDeque},
    io::Write,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::{net::UnixStream, process::CommandExt},
    },
    path::Path,
    sync::{Arc, Mutex},
};

/// One of a page's backing stores, mapped read-only from the host's shared
/// memory.
pub struct Mapping {
    pointer: *const u8,
    size: usize,
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub format: u8,
}
// SAFETY: a read-only mapping, unmapped once, when the last holder drops it.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}
impl Mapping {
    fn new(
        fd: OwnedFd,
        size: usize,
        width: u32,
        height: u32,
        pitch: u32,
        format: u8,
    ) -> Option<Self> {
        if size < pitch as usize * height as usize || pitch < width * 4 || size == 0 {
            return None;
        }
        // SAFETY: mapping `size` bytes of the descriptor the host sent, read
        // only and shared; the descriptor may close after.
        let pointer = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if pointer == libc::MAP_FAILED {
            return None;
        }
        Some(Self {
            pointer: pointer as *const u8,
            size,
            width,
            height,
            pitch,
            format,
        })
    }

    /// Its bytes. Ladybird's Compositor doesn't paint into a store the app
    /// hasn't released (`ToHost::Done`), so the frame shown holds still.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is `size` bytes, alive while `self` is.
        unsafe { std::slice::from_raw_parts(self.pointer, self.size) }
    }
}
#[cfg(test)]
impl Mapping {
    /// A store of `width` × `height` pixels, each `pixel` in Ladybird's
    /// BGRA with alpha, in a file of its own rather than the host's shared
    /// memory (`filled_file`).
    pub fn filled(width: u32, height: u32, pixel: [u8; 4]) -> Self {
        let size = (width * height * 4) as usize;
        Self::new(filled_file(size, pixel), size, width, height, width * 4, 2).unwrap()
    }
}

/// `size` bytes of `pixel` over and over, in a temporary file, deleted once
/// open, as macOS has no memfd: what the host would send a store in.
#[cfg(test)]
fn filled_file(size: usize, pixel: [u8; 4]) -> OwnedFd {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("store-{}-{n}", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let bytes: Vec<u8> = pixel.iter().copied().cycle().take(size).collect();
    file.write_all(&bytes).unwrap();
    file.into()
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`, unmapped once.
        unsafe { libc::munmap(self.pointer as *mut _, self.size) };
    }
}

/// A page's frame, kept by the reader thread for the painter.
#[derive(Default)]
pub struct Frame {
    /// The page's backing stores, mapped, until the host says Ladybird let
    /// go of them (`FromHost::Retire`).
    stores: HashMap<i32, Arc<Mapping>>,
    /// The store showing the newest frame, and its id: kept, even once
    /// retired, until a newer frame replaces it, as the painter may not have
    /// copied it yet.
    pub front: Option<(i32, Arc<Mapping>)>,
    /// What changed since the painter last took the frame, in store pixels.
    pub damage: Option<(u32, u32, u32, u32)>,
    /// The UI was told and hasn't taken the frame yet.
    pub told: bool,
}

impl Frame {
    /// Drops the stores `ids`. The front one's mapping stays in `front`.
    fn retire(&mut self, ids: &[i32]) {
        for id in ids {
            self.stores.remove(id);
        }
    }

    /// The store `id` shows the newest frame, changed in `damage`. Whether
    /// the UI is to be told; nothing changes for a store it doesn't have.
    fn present(&mut self, id: i32, damage: (i32, i32, i32, i32)) -> bool {
        let Some(store) = self.stores.get(&id).cloned() else {
            return false;
        };
        let resized = self
            .front
            .as_ref()
            .is_none_or(|(_, front)| (front.width, front.height) != (store.width, store.height));
        let (x, y, w, h) = damage;
        let rect = if resized {
            (0, 0, store.width, store.height)
        } else {
            clip(x, y, w, h, store.width, store.height)
        };
        self.damage = union(self.damage, rect);
        self.front = Some((id, store));
        !std::mem::replace(&mut self.told, true)
    }
}

/// What the reader thread hands the UI.
#[allow(dead_code)]
pub enum Delivery {
    /// A page's frame changed.
    Frame(u64),
    /// Anything else the host said.
    Message(FromHost),
    /// The host went away.
    Gone,
}

pub struct Host {
    writer: Mutex<UnixStream>,
    frames: Mutex<HashMap<u64, Arc<Mutex<Frame>>>>,
}

/// The host's descriptor in the child, as `--zgx-socket 3` says.
const CHILD_FD: RawFd = 3;

impl Host {
    /// Starts the host at `path` with Ladybird's own `arguments`.
    pub fn start(
        path: &Path,
        arguments: &[String],
        deliver: UnboundedSender<Delivery>,
    ) -> std::io::Result<Arc<Self>> {
        let (ours, theirs) = UnixStream::pair()?;
        let theirs_fd = theirs.as_raw_fd();
        let mut command = std::process::Command::new(path);
        command.args(["--zgx-socket", "3"]).args(arguments);
        // SAFETY: between fork and exec only async-signal-safe calls: dup2
        // the host's end to fd 3, which clears its close-on-exec.
        unsafe {
            command.pre_exec(move || {
                let result = if theirs_fd == CHILD_FD {
                    libc::fcntl(CHILD_FD, libc::F_SETFD, 0)
                } else {
                    libc::dup2(theirs_fd, CHILD_FD)
                };
                if result < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        drop(theirs);
        Self::connected(ours, deliver, move || {
            let _ = child.wait();
        })
    }

    /// The host connected over `stream`; `on_gone` runs once it ends.
    pub(crate) fn connected(
        stream: UnixStream,
        deliver: UnboundedSender<Delivery>,
        on_gone: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Arc<Self>> {
        let reader = stream.try_clone()?;
        let host = Arc::new(Self {
            writer: Mutex::new(stream),
            frames: Mutex::new(HashMap::new()),
        });
        let read_host = host.clone();
        std::thread::Builder::new()
            .name("ladybird-host".into())
            .spawn(move || {
                read(reader, &read_host, &deliver);
                on_gone();
                let _ = deliver.unbounded_send(Delivery::Gone);
            })?;
        Ok(host)
    }

    /// Ends the host, which quits, and removes a temporary profile, once its
    /// socket closes.
    pub fn end(&self) {
        let _ = (self.writer.lock().unwrap()).shutdown(std::net::Shutdown::Both);
    }

    pub fn send(&self, message: Message) {
        let bytes = message.finish();
        // A host gone reads nothing; `Delivery::Gone` says so.
        let _ = self.writer.lock().unwrap().write_all(&bytes);
    }

    /// The page `view`'s frame, shared with the reader thread: made here,
    /// for a page made, before it asks the host for the view.
    pub fn frame(&self, view: u64) -> Arc<Mutex<Frame>> {
        self.frames.lock().unwrap().entry(view).or_default().clone()
    }

    /// The page closed: its stores go once the page lets go of the frame,
    /// and what the host still sends for it is dropped.
    pub fn forget(&self, view: u64) {
        self.frames.lock().unwrap().remove(&view);
    }

    /// The frame of `view`, if it's a page still open.
    fn open_frame(&self, view: u64) -> Option<Arc<Mutex<Frame>>> {
        self.frames.lock().unwrap().get(&view).cloned()
    }
}

/// Reads the host's messages until it goes away.
fn read(stream: UnixStream, host: &Host, deliver: &UnboundedSender<Delivery>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut fds: VecDeque<OwnedFd> = VecDeque::new();
    let mut buffer = vec![0u8; 64 * 1024];
    while let Some(read) = receive(&stream, &mut buffer, &mut fds) {
        pending.extend_from_slice(&buffer[..read]);
        let mut offset = 0;
        while pending.len() - offset >= 5 {
            let length =
                u32::from_le_bytes(pending[offset..offset + 4].try_into().unwrap()) as usize;
            if pending.len() - offset - 4 < length {
                break;
            }
            let kind = pending[offset + 4];
            if let Some(message) = protocol::parse(kind, &pending[offset + 5..offset + 4 + length])
            {
                let fd = if protocol::carries_fd(&message) {
                    fds.pop_front()
                } else {
                    None
                };
                take(host, message, fd, deliver);
            }
            offset += 4 + length;
        }
        pending.drain(..offset);
    }
}

/// One `recvmsg`: bytes into `buffer`, descriptors onto `fds`. `None` at the
/// end of the stream.
fn receive(stream: &UnixStream, buffer: &mut [u8], fds: &mut VecDeque<OwnedFd>) -> Option<usize> {
    loop {
        let mut iov = libc::iovec {
            iov_base: buffer.as_mut_ptr() as *mut _,
            iov_len: buffer.len(),
        };
        let mut control = [0u64; 16];
        // SAFETY: a zeroed msghdr pointing at our iovec and control buffer.
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr() as *mut _;
        message.msg_controllen = std::mem::size_of_val(&control) as _;
        // SAFETY: receiving into the buffers above.
        let n = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut message, 0) };
        if n < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return None;
        }
        // SAFETY: walking the control messages the kernel wrote.
        unsafe {
            let mut header = libc::CMSG_FIRSTHDR(&message);
            while !header.is_null() {
                if (*header).cmsg_level == libc::SOL_SOCKET
                    && (*header).cmsg_type == libc::SCM_RIGHTS
                {
                    let data = libc::CMSG_DATA(header) as *const RawFd;
                    let count = ((*header).cmsg_len as usize - libc::CMSG_LEN(0) as usize)
                        / std::mem::size_of::<RawFd>();
                    for i in 0..count {
                        fds.push_back(OwnedFd::from_raw_fd(data.add(i).read_unaligned()));
                    }
                }
                header = libc::CMSG_NXTHDR(&message, header);
            }
        }
        return (n > 0).then_some(n as usize);
    }
}

/// A message, on the reader thread: frames are kept here, the rest goes to
/// the UI.
fn take(host: &Host, message: FromHost, fd: Option<OwnedFd>, deliver: &UnboundedSender<Delivery>) {
    match message {
        FromHost::Store {
            view,
            id,
            width,
            height,
            pitch,
            format,
            size,
            ..
        } => {
            let Some(fd) = fd else { return };
            let Some(frame) = host.open_frame(view) else {
                return;
            };
            let Some(mapping) = Mapping::new(fd, size as usize, width, height, pitch, format)
            else {
                return;
            };
            // Kept until the host says Ladybird let go of it, which it does
            // for a resize's old stores, a new WebContent process's, a burst's
            // spares and a hidden page's.
            frame.lock().unwrap().stores.insert(id, Arc::new(mapping));
        }
        FromHost::Retire { view, ids } => {
            if let Some(frame) = host.open_frame(view) {
                frame.lock().unwrap().retire(&ids);
            }
        }
        FromHost::Present {
            view, id, damage, ..
        } => {
            let Some(frame) = host.open_frame(view) else {
                return;
            };
            let tell = frame.lock().unwrap().present(id, damage);
            if tell {
                let _ = deliver.unbounded_send(Delivery::Frame(view));
            }
        }
        other => {
            let _ = deliver.unbounded_send(Delivery::Message(other));
        }
    }
}

fn clip(x: i32, y: i32, w: i32, h: i32, width: u32, height: u32) -> (u32, u32, u32, u32) {
    let x0 = x.clamp(0, width as i32) as u32;
    let y0 = y.clamp(0, height as i32) as u32;
    let x1 = x.saturating_add(w).clamp(0, width as i32) as u32;
    let y1 = y.saturating_add(h).clamp(0, height as i32) as u32;
    (x0, y0, x1 - x0, y1 - y0)
}

fn union(a: Option<(u32, u32, u32, u32)>, b: (u32, u32, u32, u32)) -> Option<(u32, u32, u32, u32)> {
    if b.2 == 0 || b.3 == 0 {
        return a;
    }
    let Some(a) = a else { return Some(b) };
    let x0 = a.0.min(b.0);
    let y0 = a.1.min(b.1);
    let x1 = (a.0 + a.2).max(b.0 + b.2);
    let y1 = (a.1 + a.3).max(b.1 + b.3);
    Some((x0, y0, x1 - x0, y1 - y0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Weak;

    /// A host on a socket nothing answers, and what it hands the UI.
    fn host() -> (
        Arc<Host>,
        UnboundedSender<Delivery>,
        futures::channel::mpsc::UnboundedReceiver<Delivery>,
    ) {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let host = Host::connected(ours, tx.clone(), || {}).unwrap();
        (host, tx, rx)
    }

    /// The host sends view 1 the store `id`, its pixels `n`.
    fn store(host: &Host, deliver: &UnboundedSender<Delivery>, id: i32, n: u8) {
        let (width, height) = (8, 4);
        let size = (width * height * 4) as u64;
        let message = FromHost::Store {
            view: 1,
            id,
            width,
            height,
            pitch: width * 4,
            format: 2,
            premultiplied: true,
            size,
        };
        let fd = filled_file(size as usize, [n, 0, 0, 255]);
        take(host, message, Some(fd), deliver);
    }

    fn present(host: &Host, deliver: &UnboundedSender<Delivery>, id: i32) {
        let message = FromHost::Present {
            view: 1,
            id,
            damage: (0, 0, 8, 4),
            width: 8,
            height: 4,
            scale: 1.,
        };
        take(host, message, None, deliver);
    }

    fn retire(host: &Host, deliver: &UnboundedSender<Delivery>, ids: &[i32]) {
        let message = FromHost::Retire {
            view: 1,
            ids: ids.to_vec(),
        };
        take(host, message, None, deliver);
    }

    /// The mapping of view 1's store `id`, held as long as something
    /// else holds it.
    fn held(frame: &Mutex<Frame>, id: i32) -> Weak<Mapping> {
        Arc::downgrade(&frame.lock().unwrap().stores[&id])
    }

    /// The first byte of the frame in front.
    fn front(frame: &Mutex<Frame>) -> Option<(i32, u8)> {
        let frame = frame.lock().unwrap();
        frame
            .front
            .as_ref()
            .map(|(id, store)| (*id, store.bytes()[0]))
    }

    #[test]
    fn retired_stores_are_unmapped_but_the_front_one_stays_until_replaced() {
        let (host, deliver, _rx) = host();
        let frame = host.frame(1);
        for id in 1..=3 {
            store(&host, &deliver, id, id as u8);
        }
        let (one, two, three) = (held(&frame, 1), held(&frame, 2), held(&frame, 3));
        present(&host, &deliver, 1);

        retire(&host, &deliver, &[1, 2]);
        assert!(two.upgrade().is_none(), "a retired store stays mapped");
        assert!(
            one.upgrade().is_some(),
            "the front store went with no newer frame"
        );
        assert_eq!(front(&frame), Some((1, 1)), "the front frame changed");

        present(&host, &deliver, 2);
        assert_eq!(front(&frame), Some((1, 1)), "a retired store was presented");

        present(&host, &deliver, 3);
        assert_eq!(front(&frame), Some((3, 3)));
        assert!(
            one.upgrade().is_none(),
            "a replaced front store stays mapped"
        );
        assert!(three.upgrade().is_some());
    }

    #[test]
    fn a_store_sent_again_under_a_retired_id_is_mapped_anew() {
        let (host, deliver, _rx) = host();
        let frame = host.frame(1);
        store(&host, &deliver, 1, 10);
        store(&host, &deliver, 2, 20);
        present(&host, &deliver, 1);
        // A new WebContent process: its stores' ids start again.
        retire(&host, &deliver, &[1, 2]);
        store(&host, &deliver, 1, 30);
        present(&host, &deliver, 1);
        assert_eq!(front(&frame), Some((1, 30)));
        assert_eq!(frame.lock().unwrap().stores.len(), 1);
    }

    #[test]
    fn a_page_keeps_every_store_the_host_hasnt_retired() {
        let (host, deliver, _rx) = host();
        let frame = host.frame(1);
        for id in 1..=12 {
            store(&host, &deliver, id, id as u8);
        }
        assert_eq!(frame.lock().unwrap().stores.len(), 12);
        present(&host, &deliver, 1);
        assert_eq!(front(&frame), Some((1, 1)), "the oldest store was dropped");
    }

    #[test]
    fn a_closed_page_unmaps_its_stores_and_takes_no_more() {
        let (host, deliver, _rx) = host();
        let frame = host.frame(1);
        store(&host, &deliver, 1, 1);
        store(&host, &deliver, 2, 2);
        present(&host, &deliver, 1);
        let (one, two) = (held(&frame, 1), held(&frame, 2));

        host.forget(1);
        drop(frame);
        assert!(one.upgrade().is_none() && two.upgrade().is_none());

        store(&host, &deliver, 3, 3);
        present(&host, &deliver, 3);
        assert!(
            host.open_frame(1).is_none(),
            "a closed page's frame came back"
        );
    }
}
