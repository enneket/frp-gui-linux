//! frpc 日志采集：子进程 stdout/stderr → 环形缓冲 + 落盘 + 订阅通道。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// 内存中的日志环形缓冲。
#[derive(Debug)]
pub struct LogBuffer {
    lines: VecDeque<String>,
    cap: usize,
    total: u64,
}

impl LogBuffer {
    pub fn new(cap: usize) -> Self {
        Self {
            lines: VecDeque::with_capacity(cap.min(1024)),
            cap: cap.max(1),
            total: 0,
        }
    }

    pub fn push(&mut self, line: String) {
        self.total += 1;
        if self.lines.len() >= self.cap {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// 全部缓冲行（最新的在最后）。
    pub fn lines(&self) -> Vec<String> {
        self.lines.iter().cloned().collect()
    }

    /// 最近 n 行。
    pub fn tail(&self, n: usize) -> Vec<String> {
        let skip = self.lines.len().saturating_sub(n);
        self.lines.iter().skip(skip).cloned().collect()
    }

    /// 累计写入的行数。
    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

/// 日志广播器：多个消费者可各自订阅。
#[derive(Clone, Default)]
pub struct LogHub {
    subscribers: Arc<Mutex<Vec<Sender<String>>>>,
}

impl LogHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// 订阅新行。
    pub fn subscribe(&self) -> Receiver<String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut subs = self.subscribers.lock().expect("log subscribers lock");
        subs.push(tx);
        rx
    }

    /// 向所有订阅者广播一行。
    pub fn publish(&self, line: String) {
        let mut subs = self.subscribers.lock().expect("log subscribers lock");
        subs.retain(|tx| tx.send(line.clone()).is_ok());
    }
}

/// 按天归档的日志落盘器（追加写）。
///
/// 写入时会检查本地日期，跨天后自动切换到新一天的文件（`YYYYMMDD.log`）。
pub struct LogFile {
    dir: Option<PathBuf>,
    day: String,
    file: Option<std::fs::File>,
}

impl LogFile {
    /// 打开 `dir` 下当天的归档文件；`dir` 为 `None` 时创建丢弃全部写入的实例。
    pub fn open(dir: Option<&Path>) -> Self {
        let mut log = Self {
            dir: dir.map(Path::to_path_buf),
            day: String::new(),
            file: None,
        };
        log.rotate_if_needed(&SystemTime::now());
        log
    }

    /// 跨天后重新打开当天文件；打开失败时保留丢弃写入的行为。
    fn rotate_if_needed(&mut self, now: &SystemTime) {
        let Some(dir) = self.dir.as_deref() else {
            return;
        };
        let day = day_stamp(*now);
        if day == self.day && self.file.is_some() {
            return;
        }
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(format!("{day}.log"));
        self.file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        self.day = day;
    }

    pub fn write_line(&mut self, line: &str) {
        if self.dir.is_some() {
            self.rotate_if_needed(&SystemTime::now());
        }
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}

/// 读取子进程的一路输出并转发。
///
/// 多路输出（stdout/stderr）共享同一个落盘句柄，按行加锁写入避免交错。
pub fn pump<R: std::io::Read + Send + 'static>(
    reader: R,
    tag: &'static str,
    hub: LogHub,
    buffer: Arc<Mutex<LogBuffer>>,
    file: Arc<Mutex<LogFile>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let stamped = format!("[{tag}] {line}");
            if let Ok(mut b) = buffer.lock() {
                b.push(stamped.clone());
            }
            if let Ok(mut f) = file.lock() {
                f.write_line(&stamped);
            }
            hub.publish(stamped);
        }
    })
}

/// 一份已归档的按天日志（一天的 frpc 输出文件）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogFileInfo {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
}

impl LogFileInfo {
    /// 修改时间（本地时区），形如 `2026-12-19 16:20:01`。
    pub fn time_label(&self) -> String {
        format_time(self.modified)
    }

    /// 便于阅读的文件大小。
    pub fn size_label(&self) -> String {
        const KB: u64 = 1024;
        const MB: u64 = 1024 * KB;
        match self.size {
            n if n >= MB => format!("{:.1} MB", n as f64 / MB as f64),
            n if n >= KB => format!("{:.1} KB", n as f64 / KB as f64),
            n => format!("{n} B"),
        }
    }
}

fn unix_secs(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 拆出本地时区的 (年, 月, 日, 时, 分, 秒)。
#[cfg(unix)]
fn local_parts(secs: i64) -> (i32, i32, i32, i32, i32, i32) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = secs as libc::time_t;
    // localtime_r 是可重入版本，返回空指针时退回 epoch。
    let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
    if !ok {
        return (1970, 1, 1, 0, 0, 0);
    }
    (
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
    )
}

#[cfg(not(unix))]
fn local_parts(secs: i64) -> (i32, i32, i32, i32, i32, i32) {
    // 非 unix 平台退回 UTC。
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, mo, d) = civil_from_days(days);
    (
        y,
        mo,
        d,
        (rem / 3600) as i32,
        ((rem % 3600) / 60) as i32,
        (rem % 60) as i32,
    )
}

#[cfg(not(unix))]
fn civil_from_days(z: i64) -> (i32, i32, i32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((y + if m <= 2 { 1 } else { 0 }) as i32, m as i32, d as i32)
}

/// 把时间格式化为本地时间 `YYYY-MM-DD HH:MM:SS`。
pub fn format_time(t: SystemTime) -> String {
    let (y, mo, d, h, mi, s) = local_parts(unix_secs(t));
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// 归档日志文件名里的日期戳，形如 `20261219`。
fn day_stamp(t: SystemTime) -> String {
    let (y, mo, d, _, _, _) = local_parts(unix_secs(t));
    format!("{y:04}{mo:02}{d:02}")
}

/// 某一天的归档日志路径：`<dir>/YYYYMMDD.log`。
///
/// 目录不存在时由调用方或 `LogFile::open` 创建。
pub fn daily_log_path(dir: &Path, now: SystemTime) -> PathBuf {
    dir.join(format!("{}.log", day_stamp(now)))
}

/// 枚举目录下的归档日志文件，按修改时间从新到旧排序。
pub fn list_files(dir: &Path) -> Vec<LogFileInfo> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<LogFileInfo> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("log") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some(LogFileInfo {
                name,
                path,
                size: meta.len(),
                modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            })
        })
        .collect();
    files.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.name.cmp(&a.name))
    });
    files
}

/// 读取日志文件最后 `max_lines` 行。
pub fn read_lines(path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let lines: Vec<String> = BufReader::new(file).lines().map_while(Result::ok).collect();
    let skip = lines.len().saturating_sub(max_lines);
    lines[skip..].to_vec()
}

/// 删除 `dir` 下修改时间早于 `retention_days` 天前的日志文件，返回删除数量。
///
/// * `retention_days == 0` 表示永久保留，不删除任何文件。
/// * `keep` 指定的文件（正在写入的当日归档日志）永远不删。
pub fn prune_older_than(dir: &Path, retention_days: u32, keep: Option<&Path>) -> usize {
    if retention_days == 0 {
        return 0;
    }
    let Some(cutoff) =
        SystemTime::now().checked_sub(Duration::from_secs(retention_days as u64 * 86_400))
    else {
        return 0;
    };
    let mut removed = 0;
    for file in list_files(dir) {
        if keep == Some(file.path.as_path()) {
            continue;
        }
        if file.modified < cutoff && std::fs::remove_file(&file.path).is_ok() {
            removed += 1;
        }
    }
    removed
}
