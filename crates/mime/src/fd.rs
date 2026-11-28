//! Passing file descriptors: `mime attach` hands a VM's listening socket to
//! the service with its request (`SCM_RIGHTS`), and the service keeps each one
//! in systemd's file descriptor store, so a restart gets them back.

use std::env;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, SocketAddrUnix,
};

/// Sends `bytes` on `stream`, with `fd` alongside if given.
pub fn send_with_fd(
    stream: &UnixStream,
    bytes: &[u8],
    fd: Option<BorrowedFd<'_>>,
) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let fds;
    if let Some(fd) = fd {
        fds = [fd];
        control.push(SendAncillaryMessage::ScmRights(&fds));
    }
    let mut sent = rustix::net::sendmsg(
        stream,
        &[IoSlice::new(bytes)],
        &mut control,
        SendFlags::NOSIGNAL,
    )?;
    // Only the first write carries the descriptor; the rest is plain bytes.
    while sent < bytes.len() {
        sent += rustix::net::send(stream, &bytes[sent..], SendFlags::NOSIGNAL)?;
    }
    Ok(())
}

/// Reads from `stream` until a newline, at most `limit` bytes, keeping any
/// descriptors sent with them. Returns the line, without its newline, or
/// `None` if the stream ended first.
pub async fn read_line_with_fds(
    stream: &tokio::net::UnixStream,
    limit: usize,
) -> io::Result<Option<(Vec<u8>, Vec<OwnedFd>)>> {
    let mut line = Vec::new();
    let mut fds = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = stream
            .async_io(tokio::io::Interest::READABLE, || {
                let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
                let mut control = RecvAncillaryBuffer::new(&mut space);
                let r = rustix::net::recvmsg(
                    stream,
                    &mut [IoSliceMut::new(&mut buf)],
                    &mut control,
                    RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT,
                )?;
                for msg in control.drain() {
                    if let RecvAncillaryMessage::ScmRights(received) = msg {
                        fds.extend(received);
                    }
                }
                Ok(r.bytes)
            })
            .await?;
        if n == 0 {
            return Ok(None);
        }
        line.extend_from_slice(&buf[..n]);
        if let Some(end) = line.iter().position(|&b| b == b'\n') {
            if end + 1 != line.len() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "more after the request",
                ));
            }
            line.truncate(end);
            return Ok(Some((line, fds)));
        }
        if line.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too long",
            ));
        }
    }
}

/// Tells systemd `state`, if it runs the service (`NOTIFY_SOCKET`), with
/// `fd` alongside if given. Without systemd, does nothing.
pub fn notify(state: &str, fd: Option<BorrowedFd<'_>>) -> io::Result<()> {
    let Some(path) = env::var_os("NOTIFY_SOCKET") else {
        return Ok(());
    };
    let path = path.into_encoded_bytes();
    let addr = match path.strip_prefix(b"@") {
        Some(name) => SocketAddrUnix::new_abstract_name(name)?,
        None => SocketAddrUnix::new(path.as_slice())?,
    };
    let sock = rustix::net::socket_with(
        rustix::net::AddressFamily::UNIX,
        rustix::net::SocketType::DGRAM,
        rustix::net::SocketFlags::CLOEXEC,
        None,
    )?;
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    let fds;
    if let Some(fd) = fd {
        fds = [fd];
        control.push(SendAncillaryMessage::ScmRights(&fds));
    }
    rustix::net::sendmsg_addr(
        &sock,
        &addr,
        &[IoSlice::new(state.as_bytes())],
        &mut control,
        SendFlags::empty(),
    )?;
    Ok(())
}

/// Keeps `fd` in systemd's store as `name`, replacing one by that name.
pub fn store(name: &str, fd: BorrowedFd<'_>) -> io::Result<()> {
    notify(&format!("FDSTOREREMOVE=1\nFDNAME={name}"), None)?;
    notify(&format!("FDSTORE=1\nFDNAME={name}"), Some(fd))
}

/// Drops `name` from systemd's store.
pub fn unstore(name: &str) -> io::Result<()> {
    notify(&format!("FDSTOREREMOVE=1\nFDNAME={name}"), None)
}

/// The descriptors systemd gave this process at start, by name: those in its
/// store from before a restart. Empty without systemd.
pub fn from_systemd() -> Vec<(String, OwnedFd)> {
    let ours = env::var("LISTEN_PID").is_ok_and(|p| p == std::process::id().to_string());
    let count: i32 = env::var("LISTEN_FDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    let names = env::var("LISTEN_FDNAMES").unwrap_or_default();
    // SAFETY: only read once, at start; these are left unset afterwards so
    // nothing else takes the descriptors.
    unsafe {
        env::remove_var("LISTEN_PID");
        env::remove_var("LISTEN_FDS");
        env::remove_var("LISTEN_FDNAMES");
    }
    if !ours {
        return Vec::new();
    }
    let mut names = names.split(':');
    (0..count)
        .map(|i| {
            // SAFETY: systemd passes descriptors 3.. LISTEN_FDS to this process.
            let fd = unsafe { OwnedFd::from_raw_fd(3 + i) };
            let _ = rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC);
            (names.next().unwrap_or_default().to_string(), fd)
        })
        .collect()
}
