//! Root's side of the control socket: attaching and detaching VMs, and any
//! request on a Unix socket.

use std::fs;
use std::io::{self, BufRead, BufReader};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::{PermissionsExt, chown};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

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

/// The instances with a bus under `root` (`/run/mime`): one directory each,
/// by name.
pub fn instances(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The instance a host command means: the one named, or the host's only one.
/// With none running, or several and no name, why not, naming the choices.
pub fn instance_name(root: &Path, instance: Option<&str>) -> Result<String, String> {
    let all = instances(root);
    match instance {
        Some(n) => {
            if n.is_empty() || n.starts_with('.') || n.contains('/') {
                return Err(format!("{n:?} isn't an instance's name"));
            }
            if !all.is_empty() && !all.iter().any(|a| a == n) {
                return Err(format!(
                    "no mime for the instance {n:?} on this host; its instances: {}",
                    all.join(", ")
                ));
            }
            Ok(n.to_string())
        }
        None => match all.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(format!(
                "no mime is running on this host ({} is empty)",
                root.display()
            )),
            _ => Err(format!(
                "this host has several instances: say which with --instance NAME ({})",
                all.join(", ")
            )),
        },
    }
}

/// The control socket a host command goes to: the instance's under `root`.
/// `None` in a VM, where `root` doesn't exist and the bus is over vsock.
pub fn control_socket(root: &Path, instance: Option<&str>) -> Result<Option<PathBuf>, String> {
    // The directory, not the socket: only root can see into it, and anyone
    // else on the host should be told so, not sent to vsock.
    if !root.exists() {
        return Ok(None);
    }
    let name = instance_name(root, instance)?;
    Ok(Some(root.join(name).join(crate::CONTROL)))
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

/// Whether `host` is the service's own host (the name it was given with
/// `mime serve --home-host`): its VMs are attached here, not remotely.
pub fn is_home(control: &Path, host: &str) -> io::Result<bool> {
    let r = check(request(control, &Request::Ls, None)?, "ls")?;
    Ok(r["home"].as_str() == Some(host))
}

/// Tells the service at `control` that a VM runs on another host, as
/// `req` (an `AttachRemote`) says. Binds nothing.
pub fn attach_remote(control: &Path, req: &Request) -> io::Result<()> {
    check(request(control, req, None)?, "attach")?;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn root(names: &[&str]) -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mime-instances-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for n in names {
            fs::create_dir_all(dir.join(n)).unwrap();
        }
        dir
    }

    #[test]
    fn the_flag_picks_the_instances_socket() {
        let r = root(&["a", "b"]);
        assert_eq!(
            control_socket(&r, Some("b")).unwrap(),
            Some(r.join("b").join("control.sock"))
        );
        let e = control_socket(&r, Some("c")).unwrap_err();
        assert!(e.contains("a, b"), "{e}");
        assert!(control_socket(&r, Some("../x")).is_err());
    }

    #[test]
    fn one_instance_may_be_left_out() {
        let r = root(&["only"]);
        assert_eq!(
            control_socket(&r, None).unwrap(),
            Some(r.join("only").join("control.sock"))
        );
    }

    #[test]
    fn several_instances_without_the_flag_are_refused_and_named() {
        let r = root(&["a", "b"]);
        let e = control_socket(&r, None).unwrap_err();
        assert!(e.contains("--instance") && e.contains("a, b"), "{e}");
        assert!(control_socket(&root(&[]), None).is_err());
    }

    #[test]
    fn in_a_vm_there_is_no_run_directory() {
        let r = root(&[]);
        fs::remove_dir_all(&r).unwrap();
        assert_eq!(control_socket(&r, None).unwrap(), None);
    }
}
