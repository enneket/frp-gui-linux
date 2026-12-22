//! `frpc-ctl` —— frp 客户端（frpc）的核心控制库。
//!
//! 本 crate 不依赖任何 UI 框架，可独立单测与复用。职责：
//!
//! * [`binary`]：下载并校验 frpc 官方二进制
//! * [`config`]：生成 `frpc.toml`
//! * [`model`]：服务器实例与隧道的数据模型
//! * [`credentials`]：token 的受限权限存储
//! * [`process`]：frpc 子进程守护、日志采集
//! * [`admin`]：frpc admin API 客户端（status / reload / stop）
//! * [`metrics`]：frpc metricsServer 指标采集与解析
//! * [`store`]：frpc store 源客户端（动态增删隧道，免重启）
//! * [`verify`]：调 `frpc verify` 做配置预校验
//! * [`update`]：应用自身更新（查询 GitHub Release、按运行方式下载 deb / AppImage、安装）
//! * [`paths`]：各平台数据目录

pub mod admin;
pub mod binary;
pub mod config;
pub mod credentials;
pub mod logs;
pub mod metrics;
pub mod model;
pub mod paths;
pub mod process;
pub mod store;
pub mod update;
pub mod verify;

pub use model::{AppConfig, ProxyType, ServerInstance, Tunnel};
