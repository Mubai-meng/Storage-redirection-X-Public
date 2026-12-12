// 日志守护进程：经 socket 收包，按 tag 分流到滚动日志与统计文件
#[path = "../../monitor/query.rs"]
mod monitor_query;
mod rolling;
mod transport;

use libc::{c_void, recvfrom, sockaddr, sockaddr_un};
use rolling::RollingLog;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::mem;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};
use transport::{ClientSocket, bind_log_socket, reply_control, wait_readable};

const LOGS_DIR: &str = "/data/adb/modules/storage.redirect.x/logs";
const RUNNING_LOG: &str = "/data/adb/modules/storage.redirect.x/logs/running.log";
const STATS_FILE: &str = "/data/adb/modules/storage.redirect.x/stats";
const MAX_RUNNING_LINES: usize = 30_000;
const RECV_BUFFER_SIZE: usize = 8192;
const LOG_FLUSH_INTERVAL: Duration = Duration::from_secs(1);
const STATS_FLUSH_INTERVAL: Duration = Duration::from_secs(2);

const TAG_STATS: &str = "Stats";
const TAG_CONTROL: &str = "Control";
const CONTROL_CLEAR_ALL: &str = "clear-all";
const CONTROL_CLEAR_RUNNING: &str = "clear-running";
const CONTROL_FLUSH_ALL: &str = "flush-all";

fn main() {
    let command = std::env::args().nth(1);
    let arg = std::env::args().nth(2);
    let result = match command.as_deref() {
        None => run_daemon(),
        Some("monitor-query") => {
            let args: Vec<String> = std::env::args().collect();
            let before = args
                .get(2)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0);
            let after = args
                .get(3)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0)
                .max(0);
            let limit = args
                .get(4)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(500)
                .clamp(1, 500);
            monitor_query::run(
                Path::new("/data/adb/modules/storage.redirect.x"),
                before,
                after,
                limit,
            )
        }
        Some("control") => run_control(arg),
        Some("running-tail") => run_log_query(arg, false),
        Some("running-export") => run_log_query(None, true),
        Some(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: srx_logd [monitor-query | running-tail [lines] | running-export | control <command>]",
        )),
    };
    if let Err(error) = result {
        let _ = writeln!(io::stderr(), "srx_logd: {error}");
        std::process::exit(1);
    }
}

fn run_daemon() -> io::Result<()> {
    fs::create_dir_all(LOGS_DIR)?;
    let fd = bind_log_socket()?;
    let mut state = LogState::new()?;
    let mut buffer = [0u8; RECV_BUFFER_SIZE];

    loop {
        state.flush_due()?;
        match wait_readable(fd.as_raw_fd(), state.poll_timeout_ms()) {
            Ok(false) => continue,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
            Ok(true) => {}
        }
        let mut sender: sockaddr_un = unsafe { mem::zeroed() };
        let mut sender_len = mem::size_of_val(&sender) as libc::socklen_t;
        let size = unsafe {
            recvfrom(
                fd.as_raw_fd(),
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len(),
                0,
                &mut sender as *mut _ as *mut sockaddr,
                &mut sender_len,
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
        let Ok(text) = std::str::from_utf8(&buffer[..size as usize]) else {
            continue;
        };
        let result = state.handle(text);
        if parse_packet(text).is_some_and(|(_, tag, _)| tag == TAG_CONTROL) {
            if let Err(error) = reply_control(fd.as_raw_fd(), &sender, sender_len, &result) {
                let _ = writeln!(io::stderr(), "srx_logd: control reply failed: {error}");
            }
            if let Err(error) = result {
                let _ = writeln!(io::stderr(), "srx_logd: control failed: {error}");
            }
        } else {
            result?;
        }
    }
}

fn run_monitor_command(command: &str) -> io::Result<()> {
    let status = std::process::Command::new("/system/bin/app_process")
        .env(
            "CLASSPATH",
            "/data/adb/modules/storage.redirect.x/monitor.dex",
        )
        .args([
            "/system/bin",
            "org.srx.monitor.MonitorServer",
            "/data/adb/modules/storage.redirect.x",
            command,
        ])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("monitor control failed"))
    }
}

fn run_control(command: Option<String>) -> io::Result<()> {
    let Some(command) = command.filter(|value| !value.is_empty()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "missing control command",
        ));
    };
    if command == "monitor-policy" {
        return run_monitor_command("policy");
    }
    if command == "clear-monitor" {
        return monitor_query::clear(Path::new("/data/adb/modules/storage.redirect.x"));
    }
    if command == CONTROL_CLEAR_ALL {
        monitor_query::clear(Path::new("/data/adb/modules/storage.redirect.x"))?;
    }
    request_control(&command)
}

fn request_control(command: &str) -> io::Result<()> {
    let socket = ClientSocket::new()?;
    socket.send('I', TAG_CONTROL, command)?;
    socket.wait_ack()
}

fn run_log_query(line_count: Option<String>, export_all: bool) -> io::Result<()> {
    let tail_lines = if export_all {
        None
    } else {
        let count = match line_count {
            Some(value) => value.parse::<usize>().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid log line count")
            })?,
            None => 500,
        };
        Some(count.clamp(1, 500))
    };
    request_control(CONTROL_FLUSH_ALL)?;
    let mut output = BufWriter::new(io::stdout().lock());
    rolling::write_logs(Path::new(RUNNING_LOG), tail_lines, &mut output)?;
    output.flush()
}

struct LogState {
    running: RollingLog,
    stats_total: i64,
    log_flush_deadline: Option<Instant>,
    stats_flush_deadline: Option<Instant>,
}

impl LogState {
    fn new() -> io::Result<Self> {
        Ok(Self {
            running: RollingLog::open(RUNNING_LOG, MAX_RUNNING_LINES)?,
            stats_total: read_stats_total()?,
            log_flush_deadline: None,
            stats_flush_deadline: None,
        })
    }

    fn handle(&mut self, packet: &str) -> io::Result<()> {
        let Some((level, tag, message)) = parse_packet(packet) else {
            return Ok(());
        };

        match tag {
            TAG_STATS => self.handle_stats(message),
            TAG_CONTROL => return self.handle_control(message),
            _ => {
                let line = format_running_line(level, tag, message);
                self.running.append(&line)?;
                if self.running.has_pending() {
                    self.log_flush_deadline
                        .get_or_insert_with(|| Instant::now() + LOG_FLUSH_INTERVAL);
                } else {
                    self.log_flush_deadline = None;
                }
            }
        }
        Ok(())
    }

    fn poll_timeout_ms(&self) -> i32 {
        let deadline = self.log_flush_deadline
            .into_iter()
            .chain(self.stats_flush_deadline)
            .min();
        let Some(deadline) = deadline else {
            return -1;
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return 0;
        }
        remaining.as_millis().max(1).min(i32::MAX as u128) as i32
    }

    fn flush_due(&mut self) -> io::Result<()> {
        let now = Instant::now();
        if self.log_flush_deadline.is_some_and(|deadline| deadline <= now) {
            self.running.flush()?;
            self.log_flush_deadline = None;
        }
        if self.stats_flush_deadline.is_some_and(|deadline| deadline <= now) {
            self.flush_stats()?;
        }
        Ok(())
    }

    fn handle_stats(&mut self, message: &str) {
        let Some(value) = message.strip_prefix('+') else {
            return;
        };
        let Ok(delta) = value.trim().parse::<i64>() else {
            return;
        };
        if delta <= 0 {
            return;
        }

        self.stats_total = self.stats_total.saturating_add(delta);
        self.stats_flush_deadline
            .get_or_insert_with(|| Instant::now() + STATS_FLUSH_INTERVAL);
    }

    fn handle_control(&mut self, message: &str) -> io::Result<()> {
        match message {
            CONTROL_CLEAR_ALL | CONTROL_CLEAR_RUNNING => {
                self.running.clear()?;
                self.log_flush_deadline = None;
                Ok(())
            }
            CONTROL_FLUSH_ALL => self.flush_all(),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown log control command",
            )),
        }
    }

    fn flush_all(&mut self) -> io::Result<()> {
        let running_result = self.running.flush();
        if running_result.is_ok() {
            self.log_flush_deadline = None;
        }
        let stats_result = self.flush_stats();
        running_result.and(stats_result)
    }

    fn flush_stats(&mut self) -> io::Result<()> {
        if self.stats_flush_deadline.is_none() {
            return Ok(());
        }
        let path = match fs::canonicalize(STATS_FILE) {
            Ok(path) => path,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::symlink_metadata(STATS_FILE) {
                    Ok(_) => return Err(error),
                    Err(metadata_error) if metadata_error.kind() == io::ErrorKind::NotFound => {
                        STATS_FILE.into()
                    }
                    Err(metadata_error) => return Err(metadata_error),
                }
            }
            Err(error) => return Err(error),
        };
        let temp_path = path.with_extension("tmp");
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&temp_path)?;
        match fs::metadata(&path) {
            Ok(metadata) => file.set_permissions(metadata.permissions())?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        writeln!(&file, "{}", self.stats_total)?;
        fs::rename(temp_path, path)?;
        self.stats_flush_deadline = None;
        Ok(())
    }
}

impl Drop for LogState {
    fn drop(&mut self) {
        if let Err(error) = self.flush_all() {
            let _ = writeln!(io::stderr(), "srx_logd: final flush failed: {error}");
        }
    }
}

fn parse_packet(packet: &str) -> Option<(&str, &str, &str)> {
    let mut parts = packet.splitn(3, '\t');
    let level = parts.next()?;
    let tag = parts.next()?;
    let message = parts.next()?;
    if level.is_empty() || tag.is_empty() || message.is_empty() {
        return None;
    }
    Some((level, tag, message))
}

fn format_running_line(level: &str, tag: &str, message: &str) -> String {
    let now = timestamp_text();
    if message.starts_with("[Rs") || message.starts_with("[Kt") {
        return format!("{now} {message}");
    }

    let source = if tag == "SRX" { "Jv" } else { "Rs" };
    format!("{now} [{source}{}] {message}", level_text(level))
}

fn level_text(level: &str) -> &'static str {
    match level.as_bytes().first().copied() {
        Some(b'V') => "Verbose",
        Some(b'D') => "Debug",
        Some(b'I') => "Info",
        Some(b'W') => "Warn",
        Some(b'E') => "Error",
        _ => "Info",
    }
}

fn timestamp_text() -> String {
    let mut now: libc::time_t = 0;
    unsafe {
        libc::time(&mut now as *mut libc::time_t);
    }
    let mut tm_value: libc::tm = unsafe { mem::zeroed() };
    let tm_ptr = unsafe { libc::localtime_r(&now as *const libc::time_t, &mut tm_value) };
    if tm_ptr.is_null() {
        return "00/00 00:00:00".to_string();
    }

    let mut buffer = [0u8; 32];
    let fmt = b"%m/%d %H:%M:%S\0";
    let written = unsafe {
        libc::strftime(
            buffer.as_mut_ptr() as *mut _,
            buffer.len(),
            fmt.as_ptr() as *const _,
            &tm_value as *const _,
        )
    };
    if written == 0 {
        return "00/00 00:00:00".to_string();
    }
    String::from_utf8_lossy(&buffer[..written]).to_string()
}

fn read_stats_total() -> io::Result<i64> {
    let text = match fs::read_to_string(STATS_FILE) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    if text.trim().is_empty() {
        return Ok(0);
    }
    match text.trim().parse::<i64>() {
        Ok(total) if total >= 0 => Ok(total),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid redirect statistics total",
        )),
    }
}
