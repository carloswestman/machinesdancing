//! Root's side of the control socket: attaching and detaching VMs, and any
//! request on a Unix socket.

use std::fs;
use std::io::{self, BufRead, BufReader};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use jete::vm::Vm;
use serde_json::Value;

use crate::config::Compiled;
use crate::proto::{Config, Request};

/// Sends `req` to the service at `socket`, with `fd` alongside if given, and
/// returns its response, whether it succeeded or not.
pub fn request(socket: &Path, req: &Request, fd: Option<BorrowedFd<'_>>) -> io::Result<Value> {
    let stream = UnixStream::connect(socket).map_err(|e| unreachable(e, socket))?;
    let mut line = serde_json::to_vec(req)?;
    line.push(b'\n');
    crate::fd::send_with_fd(&stream, &line, fd)?;
    let mut response = String::new();
    BufReader::new(stream).read_line(&mut response)?;
    parse_response(&response)
}

pub fn parse_response(line: &str) -> io::Result<Value> {
    if line.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the bus closed the connection",
        ));
    }
    serde_json::from_str(line)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("bad response: {e}")))
}

fn unreachable(e: io::Error, path: &Path) -> io::Error {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => io::Error::new(
            e.kind(),
            format!(
                "can't reach the bus at {}: is mime running? ({e})",
                path.display()
            ),
        ),
        io::ErrorKind::PermissionDenied => io::Error::new(
            e.kind(),
            format!(
                "{}: {e}; on the host, mime runs as root (sudo)",
                path.display()
            ),
        ),
        _ => e,
    }
}

fn check(r: Value, what: &str) -> io::Result<Value> {
    if r["ok"] == Value::Bool(true) {
        Ok(r)
    } else {
        let reason = r["error"].as_str().unwrap_or("no reason given");
        Err(io::Error::other(format!("{what}: {reason}")))
    }
}

/// Makes the socket `vm`'s connections to mime's port arrive at, gives it to
/// the VM's user, and passes it to the service at `control` with the VM's
/// configuration. Keeps nothing open. Run as root.
pub fn attach(control: &Path, vm: &Vm, config: Config) -> io::Result<()> {
    // Checked here too, so a mistake shows before anything is made.
    Compiled::new(config.clone()).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    if !vm.is_running() {
        return Err(io::Error::other(format!("VM {} isn't running", vm.id)));
    }
    let path = vm.vsock_listener(crate::PORT);
    match fs::remove_file(&path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let listener = UnixListener::bind(&path)?;
    // Firecracker connects to it as the VM's user.
    chown(&path, Some(vm.uid), Some(vm.uid))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;

    let req = Request::Attach {
        vm: vm.id.clone(),
        config,
    };
    let r = request(control, &req, Some(listener.as_fd()));
    match r.and_then(|r| check(r, "attach")) {
        Ok(_) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&path);
            Err(e)
        }
    }
}

/// Tells the service at `control` to stop listening for VM `id`, and removes
/// the VM's socket if it's still there. Run as root.
pub fn detach(control: &Path, id: &str) -> io::Result<()> {
    let req = Request::Detach { vm: id.to_string() };
    check(request(control, &req, None)?, "detach")?;
    if let Ok(vm) = Vm::load(&jete::vm::Host::default(), id) {
        let _ = fs::remove_file(vm.vsock_listener(crate::PORT));
    }
    Ok(())
}
