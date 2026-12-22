//! 采集 frpc metricsServer 暴露的 Prometheus 文本指标。
//!
//! frp v0.72 的 frpc 只暴露 Go 运行时指标（内存、goroutine 等）；
//! 这里同时兼容 `traffic_in` / `traffic_out` 流量计数，若当前版本或服务端提供则一并汇总。

use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

/// 一次指标采集的结果。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MetricsSnapshot {
    /// Go 运行时堆内存占用（`go_memstats_alloc_bytes`）。
    pub memory_bytes: Option<u64>,
    /// 当前 goroutine 数量（`go_goroutines`）。
    pub goroutines: Option<u64>,
    /// 入站流量累计（`traffic_in` 类指标汇总）。
    pub traffic_in_bytes: Option<u64>,
    /// 出站流量累计（`traffic_out` 类指标汇总）。
    pub traffic_out_bytes: Option<u64>,
}

impl MetricsSnapshot {
    /// 是否采集到了流量计数。
    pub fn has_traffic(&self) -> bool {
        self.traffic_in_bytes.is_some() || self.traffic_out_bytes.is_some()
    }
}

/// 拉取 `http://127.0.0.1:<port>/metrics` 并解析。
pub fn fetch(port: u16, timeout: Duration) -> Result<MetricsSnapshot> {
    let url = format!("http://127.0.0.1:{port}/metrics");
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_millis(500)))
        .timeout_global(Some(timeout))
        .build()
        .new_agent();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| anyhow!("{e}"))
        .with_context(|| format!("请求 {url} 失败"))?;
    let status = resp.status().as_u16();
    let text = resp.into_body().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        bail!("metrics 接口返回 {status}");
    }
    Ok(parse(&text))
}

/// 解析 Prometheus 文本格式指标。
pub fn parse(text: &str) -> MetricsSnapshot {
    let mut snap = MetricsSnapshot::default();
    let mut traffic_in = 0u64;
    let mut traffic_out = 0u64;
    let mut has_in = false;
    let mut has_out = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((metric, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Some(value) = rest
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<f64>().ok())
        else {
            continue;
        };
        if !value.is_finite() || value < 0.0 {
            continue;
        }
        let name = metric.split('{').next().unwrap_or(metric);
        let val = value.round() as u64;
        match name {
            "go_memstats_alloc_bytes" => snap.memory_bytes = Some(val),
            "go_goroutines" => snap.goroutines = Some(val),
            _ if is_traffic_in(name) => {
                traffic_in = traffic_in.saturating_add(val);
                has_in = true;
            }
            _ if is_traffic_out(name) => {
                traffic_out = traffic_out.saturating_add(val);
                has_out = true;
            }
            _ => {}
        }
    }
    if has_in {
        snap.traffic_in_bytes = Some(traffic_in);
    }
    if has_out {
        snap.traffic_out_bytes = Some(traffic_out);
    }
    snap
}

fn is_traffic_in(name: &str) -> bool {
    name == "traffic_in" || name.ends_with("_traffic_in") || name.ends_with("_traffic_in_total")
}

fn is_traffic_out(name: &str) -> bool {
    name == "traffic_out" || name.ends_with("_traffic_out") || name.ends_with("_traffic_out_total")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析运行时与流量指标() {
        let text = r#"
# HELP go_goroutines Number of goroutines
go_goroutines 47
go_memstats_alloc_bytes 1.19336e+06
# HELP frp_server_traffic_in The total in traffic
frp_server_traffic_in{name="web",type="tcp"} 100
frp_server_traffic_in{name="ssh",type="tcp"} 50
frp_server_traffic_out{name="web",type="tcp"} 200
"#;
        let snap = parse(text);
        assert_eq!(snap.goroutines, Some(47));
        assert_eq!(snap.memory_bytes, Some(1_193_360));
        assert_eq!(snap.traffic_in_bytes, Some(150));
        assert_eq!(snap.traffic_out_bytes, Some(200));
        assert!(snap.has_traffic());
    }

    #[test]
    fn 仅运行时指标时不产生流量数据() {
        let text = "go_goroutines 8\ngo_memstats_alloc_bytes 4096\n";
        let snap = parse(text);
        assert_eq!(snap.goroutines, Some(8));
        assert_eq!(snap.memory_bytes, Some(4096));
        assert!(!snap.has_traffic());
    }
}
