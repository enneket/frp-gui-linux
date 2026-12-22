//! 按天归档日志（同一天追加到同一份）与保留天数清理。

use std::fs;
use std::time::{Duration, SystemTime};

use frpc_ctl::logs::{
    daily_log_path, format_time, list_files, prune_older_than, read_lines, LogFile,
};
use frpc_ctl::model::AppConfig;

#[test]
fn daily_log_path_is_named_by_day_and_stable_within_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_782_000_000);
    let path = daily_log_path(dir.path(), now);
    assert_eq!(path.parent(), Some(dir.path()));
    assert_eq!(
        path,
        daily_log_path(dir.path(), now),
        "同一天应指向同一份日志"
    );
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name.len(), 12, "文件名应为 YYYYMMDD.log：{name}");
    assert!(name[..8].chars().all(|c| c.is_ascii_digit()));
    assert!(name.ends_with(".log"));
}

#[test]
fn list_files_sorts_newest_first_and_read_lines_tails() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("20261218-100000.log");
    let new = dir.path().join("20261219-100000.log");
    fs::write(&old, "old1\nold2\n").unwrap();
    fs::write(&new, "n1\nn2\nn3\n").unwrap();
    // 其它扩展名不应被当作日志
    fs::write(dir.path().join("notes.txt"), "x").unwrap();

    let old_time = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(old_time)
        .unwrap();

    let files = list_files(dir.path());
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].name, "20261219-100000.log");
    assert_eq!(files[1].name, "20261218-100000.log");

    let tail = read_lines(&new, 2);
    assert_eq!(tail, vec!["n2".to_string(), "n3".to_string()]);
    assert_eq!(read_lines(&dir.path().join("missing.log"), 10).len(), 0);
}

#[test]
fn prune_removes_expired_files_but_respects_keep_and_zero_days() {
    let dir = tempfile::tempdir().unwrap();
    let stale = dir.path().join("stale.log");
    let fresh = dir.path().join("fresh.log");
    let kept = dir.path().join("kept.log");
    for p in [&stale, &fresh, &kept] {
        fs::write(p, "line\n").unwrap();
    }
    let ten_days_ago = SystemTime::now() - Duration::from_secs(10 * 86_400);
    for p in [&stale, &kept] {
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(ten_days_ago)
            .unwrap();
    }

    // 0 天 = 永久保留：全部不动
    assert_eq!(prune_older_than(dir.path(), 0, None), 0);
    assert_eq!(list_files(dir.path()).len(), 3);

    // 保留 7 天：删掉 10 天前的，但 keep 指定的不删
    let removed = prune_older_than(dir.path(), 7, Some(kept.as_path()));
    assert_eq!(removed, 1);
    let remaining: Vec<String> = list_files(dir.path()).into_iter().map(|f| f.name).collect();
    assert!(remaining.contains(&"fresh.log".to_string()));
    assert!(remaining.contains(&"kept.log".to_string()));
    assert!(!remaining.contains(&"stale.log".to_string()));
}

#[test]
fn log_file_appends_to_daily_file_and_formats_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut file = LogFile::open(Some(dir.path()));
    file.write_line("[out] hello");
    file.write_line("[err] world");
    // 追加语义：同一天重新打开不会清空旧内容，且只生成一份当天文件
    let mut file2 = LogFile::open(Some(dir.path()));
    file2.write_line("[out] again");
    let files = list_files(dir.path());
    assert_eq!(files.len(), 1);
    let lines = read_lines(&files[0].path, 10);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "[out] hello");

    let label = format_time(SystemTime::UNIX_EPOCH);
    assert_eq!(label.len(), 19);
    assert!(label.contains('-') && label.contains(':'));
}

#[test]
fn app_config_retention_days_defaults_and_roundtrips() {
    // 旧 app.json 没有 log_retention_days 字段 → 默认 7 天
    let old_json = r#"{"servers":[]}"#;
    let cfg: AppConfig = serde_json::from_str(old_json).unwrap();
    assert_eq!(cfg.log_retention_days, 7);
    assert_eq!(AppConfig::default().log_retention_days, 7);

    let custom = r#"{"servers":[],"log_retention_days":30}"#;
    let cfg: AppConfig = serde_json::from_str(custom).unwrap();
    assert_eq!(cfg.log_retention_days, 30);

    let json = serde_json::to_string(&cfg).unwrap();
    assert!(json.contains("\"log_retention_days\":30"));
}
