//! frpc 日志采集：子进程 stdout/stderr → 环形缓冲 + 落盘 + 订阅通道。

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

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

/// 日志落盘器（追加写）。
pub struct LogFile {
    file: Option<std::fs::File>,
}

impl LogFile {
    /// 打开日志文件；路径为 `None` 时创建一个丢弃全部写入的实例。
    pub fn open(path: Option<&Path>) -> Self {
        let file = path.and_then(|p| {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        });
        Self { file }
    }

    pub fn write_line(&mut self, line: &str) {
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}

/// 读取子进程的一路输出并转发。
pub fn pump<R: std::io::Read + Send + 'static>(
    reader: R,
    tag: &'static str,
    hub: LogHub,
    buffer: Arc<Mutex<LogBuffer>>,
    mut file: LogFile,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let reader = BufReader::new(reader);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let stamped = format!("[{tag}] {line}");
            if let Ok(mut b) = buffer.lock() {
                b.push(stamped.clone());
            }
            file.write_line(&stamped);
            hub.publish(stamped);
        }
    })
}
