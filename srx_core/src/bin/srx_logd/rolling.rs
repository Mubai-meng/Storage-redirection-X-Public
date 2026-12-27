// 固定分段轮转：当前段和历史段合计保留约 max_lines 行
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

pub(crate) const LOG_SEGMENT_COUNT: usize = 6;
const FLUSH_BATCH_LINES: usize = 64;

pub(crate) struct RollingLog {
    path: PathBuf,
    segment_lines: usize,
    line_count: usize,
    pending_flush: usize,
    writer: BufWriter<File>,
}

impl RollingLog {
    pub(crate) fn open(path: impl Into<PathBuf>, max_lines: usize) -> io::Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let _lock = lock_log(&path, libc::LOCK_EX)?;
        OpenOptions::new().create(true).append(true).open(&path)?;
        let segment_lines = max_lines.div_ceil(LOG_SEGMENT_COUNT);
        let mut line_count = count_lines(&path)?;
        if line_count > segment_lines {
            split_existing_log(&path, line_count, max_lines, segment_lines)?;
            line_count = (line_count.min(max_lines) - 1) % segment_lines + 1;
        }
        let file = OpenOptions::new().append(true).open(&path)?;
        Ok(Self {
            line_count,
            segment_lines,
            path,
            pending_flush: 0,
            writer: BufWriter::new(file),
        })
    }

    pub(crate) fn append(&mut self, line: &str) -> io::Result<()> {
        if line.is_empty() {
            return Ok(());
        }
        if self.line_count >= self.segment_lines {
            self.rotate()?;
        }
        writeln!(self.writer, "{line}")?;
        self.line_count += 1;
        self.pending_flush += 1;
        if self.pending_flush >= FLUSH_BATCH_LINES {
            self.flush()?;
        }
        Ok(())
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.pending_flush > 0
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()?;
        self.pending_flush = 0;
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        let _lock = lock_log(&self.path, libc::LOCK_EX)?;
        let permissions = self.writer.get_ref().metadata()?.permissions();
        for index in (1..LOG_SEGMENT_COUNT - 1).rev() {
            let source = segment_path(&self.path, index);
            let destination = segment_path(&self.path, index + 1);
            match fs::rename(source, destination) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        fs::rename(&self.path, segment_path(&self.path, 1))?;
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&self.path)?;
        file.set_permissions(permissions)?;
        self.writer = BufWriter::new(file);
        self.line_count = 0;
        Ok(())
    }

    pub(crate) fn clear(&mut self) -> io::Result<()> {
        self.flush()?;
        let _lock = lock_log(&self.path, libc::LOCK_EX)?;
        self.writer.get_ref().set_len(0)?;
        self.line_count = 0;
        for index in 1..LOG_SEGMENT_COUNT {
            match fs::remove_file(segment_path(&self.path, index)) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

fn segment_path(path: &Path, index: usize) -> PathBuf {
    if index == 0 {
        return path.to_path_buf();
    }
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn lock_log(path: &Path, operation: libc::c_int) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))?;
    loop {
        if unsafe { libc::flock(file.as_raw_fd(), operation) } == 0 {
            return Ok(file);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

fn count_lines(path: &Path) -> io::Result<usize> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    let mut count = 0;
    while reader.read_until(b'\n', &mut line)? > 0 {
        count += 1;
        line.clear();
    }
    Ok(count)
}

// 旧单文件仅在首次打开时流式拆段，后续轮转只移动目录项。
fn split_existing_log(
    path: &Path,
    line_count: usize,
    max_lines: usize,
    segment_lines: usize,
) -> io::Result<()> {
    let mut reader = BufReader::new(File::open(path)?);
    let permissions = reader.get_ref().metadata()?.permissions();
    let retained_lines = line_count.min(max_lines);
    let mut line = Vec::new();
    for _ in 0..line_count - retained_lines {
        reader.read_until(b'\n', &mut line)?;
        line.clear();
    }
    let oldest_index = (retained_lines - 1) / segment_lines;
    for index in (0..=oldest_index).rev() {
        let destination = segment_path(path, index).with_extension(format!("split-{index}"));
        let file = File::create(destination)?;
        file.set_permissions(permissions.clone())?;
        let mut writer = BufWriter::new(file);
        let lines = if index == 0 {
            (retained_lines - 1) % segment_lines + 1
        } else {
            segment_lines
        };
        for _ in 0..lines {
            if reader.read_until(b'\n', &mut line)? == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            writer.write_all(&line)?;
            line.clear();
        }
        writer.flush()?;
    }
    for index in (0..=oldest_index).rev() {
        let destination = segment_path(path, index);
        fs::rename(
            destination.with_extension(format!("split-{index}")),
            destination,
        )?;
    }
    Ok(())
}

pub(crate) fn write_logs(
    path: &Path,
    tail_lines: Option<usize>,
    output: &mut impl Write,
) -> io::Result<()> {
    let _lock = lock_log(path, libc::LOCK_SH)?;
    let mut files = Vec::with_capacity(LOG_SEGMENT_COUNT);
    for index in 0..LOG_SEGMENT_COUNT {
        match File::open(segment_path(path, index)) {
            Ok(file) => {
                let size = file.metadata()?.len();
                files.push(std::io::Read::take(file, size));
            }
            Err(error) if index > 0 && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let Some(limit) = tail_lines else {
        for mut file in files.into_iter().rev() {
            io::copy(&mut file, output)?;
        }
        return Ok(());
    };

    let mut selected = VecDeque::new();
    for file in files {
        let remaining = limit.saturating_sub(selected.len());
        if remaining == 0 {
            break;
        }
        let mut lines = VecDeque::new();
        let mut reader = BufReader::new(file);
        loop {
            let mut line = Vec::new();
            if reader.read_until(b'\n', &mut line)? == 0 {
                break;
            }
            if lines.len() == remaining {
                lines.pop_front();
            }
            lines.push_back(line);
        }
        lines.append(&mut selected);
        selected = lines;
    }
    for line in selected {
        output.write_all(&line)?;
    }
    Ok(())
}
