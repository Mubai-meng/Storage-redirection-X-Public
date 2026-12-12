// 抽象命名空间 Unix DGRAM socket：守护端绑定与带回执控制命令
use libc::{
    AF_UNIX, POLLERR, POLLHUP, POLLIN, POLLNVAL, SOCK_CLOEXEC, SOCK_DGRAM, SOCK_NONBLOCK,
    SOL_SOCKET, SO_RCVBUF, bind, c_void, poll, pollfd, recv, sendto, setsockopt, sockaddr,
    sockaddr_un, socket,
};
use std::fs;
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

// 与模块侧 module_paths::LOGD_SOCKET_NAME_FILE 一致，由 post-fs-data 每次开机随机生成
const SOCKET_NAME_FILE: &str = "/dev/srx_config/.logd_socket";
const SOCKET_RECV_BUFFER_BYTES: libc::c_int = 512 * 1024;
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);

fn new_socket() -> io::Result<OwnedFd> {
    let fd = unsafe { socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

pub(crate) fn bind_log_socket() -> io::Result<OwnedFd> {
    let (addr, len) = socket_addr()?;
    let fd = new_socket()?;
    let recv_buffer = SOCKET_RECV_BUFFER_BYTES;
    let ret = unsafe {
        setsockopt(
            fd.as_raw_fd(),
            SOL_SOCKET,
            SO_RCVBUF,
            &recv_buffer as *const _ as *const _,
            mem::size_of_val(&recv_buffer) as libc::socklen_t,
        )
    };
    if ret != 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { bind(fd.as_raw_fd(), &addr as *const _ as *const sockaddr, len) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

pub(crate) fn wait_readable(fd: i32, timeout_ms: i32) -> io::Result<bool> {
    let mut descriptor = pollfd {
        fd,
        events: POLLIN,
        revents: 0,
    };
    let result = unsafe { poll(&mut descriptor, 1, timeout_ms) };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    if descriptor.revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
        return Err(io::Error::other("log socket poll failed"));
    }
    Ok(result > 0 && descriptor.revents & POLLIN != 0)
}

// 名字缺失时报错，不回落到固定名字。
fn socket_addr() -> io::Result<(sockaddr_un, libc::socklen_t)> {
    let text = fs::read_to_string(SOCKET_NAME_FILE)?;
    let name = text.trim().as_bytes();
    let mut addr: sockaddr_un = unsafe { mem::zeroed() };
    addr.sun_family = AF_UNIX as _;
    if name.is_empty() || name.len() + 1 > addr.sun_path.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid log socket name",
        ));
    }
    for (index, byte) in name.iter().enumerate() {
        addr.sun_path[index + 1] = *byte as _;
    }
    Ok((addr, sockaddr_un_len(name.len() + 1)))
}

fn sockaddr_un_len(path_len: usize) -> libc::socklen_t {
    (mem::size_of::<libc::sa_family_t>() + path_len) as libc::socklen_t
}

pub(crate) fn reply_control(
    fd: i32,
    addr: &sockaddr_un,
    addr_len: libc::socklen_t,
    result: &io::Result<()>,
) -> io::Result<()> {
    if addr_len <= sockaddr_un_len(0) {
        return Ok(());
    }
    let response = match result {
        Ok(()) => "OK".to_string(),
        Err(error) => format!("ERROR {error}"),
    };
    send_packet(fd, addr, addr_len, &response)
}

fn send_packet(fd: i32, addr: &sockaddr_un, addr_len: libc::socklen_t, packet: &str) -> io::Result<()> {
    let result = unsafe {
        sendto(
            fd,
            packet.as_ptr() as *const c_void,
            packet.len(),
            0,
            addr as *const _ as *const sockaddr,
            addr_len,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    if result as usize != packet.len() {
        return Err(io::Error::from(io::ErrorKind::WriteZero));
    }
    Ok(())
}

pub(crate) struct ClientSocket {
    fd: OwnedFd,
    addr: sockaddr_un,
    addr_len: libc::socklen_t,
}

impl ClientSocket {
    pub(crate) fn new() -> io::Result<Self> {
        let (addr, addr_len) = socket_addr()?;
        let fd = new_socket()?;
        let mut local: sockaddr_un = unsafe { mem::zeroed() };
        local.sun_family = AF_UNIX as _;
        // 只传 family 触发内核分配抽象地址，回执无需临时文件。
        let result = unsafe {
            bind(
                fd.as_raw_fd(),
                &local as *const _ as *const sockaddr,
                sockaddr_un_len(0),
            )
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd,
            addr,
            addr_len,
        })
    }

    pub(crate) fn send(&self, level: char, tag: &str, message: &str) -> io::Result<()> {
        if tag.is_empty() || message.is_empty() || tag.contains(['\t', '\n', '\r']) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid control packet",
            ));
        }
        let message = message.replace(['\n', '\r', '\t'], " ");
        let packet = format!("{level}\t{tag}\t{message}");
        send_packet(self.fd.as_raw_fd(), &self.addr, self.addr_len, &packet)
    }

    pub(crate) fn wait_ack(&self) -> io::Result<()> {
        let deadline = Instant::now() + CONTROL_TIMEOUT;
        let mut buffer = [0u8; 1024];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "log control acknowledgement timed out",
                ));
            }
            let timeout_ms = remaining.as_millis().max(1).min(i32::MAX as u128) as i32;
            match wait_readable(self.fd.as_raw_fd(), timeout_ms) {
                Ok(false) => continue,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
                Ok(true) => {}
            }
            let size = unsafe {
                recv(
                    self.fd.as_raw_fd(),
                    buffer.as_mut_ptr() as *mut c_void,
                    buffer.len(),
                    0,
                )
            };
            if size < 0 {
                let error = io::Error::last_os_error();
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) {
                    continue;
                }
                return Err(error);
            }
            let response = &buffer[..size as usize];
            if response == b"OK" {
                return Ok(());
            }
            return Err(io::Error::other(
                String::from_utf8_lossy(response).into_owned(),
            ));
        }
    }
}
