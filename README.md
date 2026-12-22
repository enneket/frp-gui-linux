# frp-gui-linux

frp **客户端**（frpc）的 Linux 桌面图形界面，用 Rust + [Rune](https://github.com/anomalyco/rune) 自研实现。

只管客户端：frps 服务端不在本项目范围内。

![概览](docs/overview.png)

## 功能

- **服务器管理**：配置多台 frps（地址、端口、token、传输协议、TLS），支持编辑（Token 留空则保持不变）与删除（删除服务器会保留历史日志）；在界面中切换当前服务器并分别启动，同一时间只运行一台 frpc。
- **隧道管理**：增删改隧道（tcp / udp / http / https / stcp / xtcp / sudp / tcpmux），本地端口、公网端口、子域名、SecretKey，支持逐条启用 / 停用。
- **热生效**：隧道变更走 frp v0.72 的 store 接口（`/api/store/proxies`），**不需要重启 frpc**；store API 不可用时自动降级为「写 store.json + `/api/reload`」。
- **启停与状态**：启动/停止 frpc，区分「连接中 / 已连接 / 重连中 / 失败」，逐条隧道显示运行状态与错误。
- **运行指标**：定时采集 frpc metricsServer（`metrics_port`），在概览页展示内存占用与协程数；若指标中包含 `traffic_in` / `traffic_out`，同时展示入站/出站流量。
- **日志**：分「本次日志」与「归档日志」两个视图。本次日志实时跟随 frpc 输出（内存保留最近 5000 行）；归档日志按天归档，同一天的 frpc 输出写入同一份带日期的日志文件，保留天数可配置（默认 7 天，0 表示永久保留），到期自动清理。
- **系统托盘**：应用图标（运行中镜筒绿色、停止灰色）；菜单可启停、显示窗口、退出。关闭窗口后进程留在托盘。
- **开机自启**：用 `systemd --user` 单元，免密；会记住上次运行中的服务器，启动后自动恢复运行（手动停止后则不恢复）。
- **凭据**：token 优先存系统钥匙串（Secret Service），不可用时降级为 0600 权限文件，不阻断使用。
- **崩溃自动恢复**：frpc 异常退出后指数退避自动重启（1s → 2s → 4s …上限 30s）。
- **版本与更新**：侧边栏底部显示当前版本号；「检查更新」查询 GitHub 最新 Release，发现新版本后按当前运行方式一键更新：deb 安装版通过系统授权窗口（pkexec）安装，AppImage 版直接替换当前 AppImage 文件，完成后重启应用生效。

## 环境依赖

Ubuntu 24.04 / 26.04 桌面环境。

Rune 依赖 winit + wgpu，编译和运行需要下面这些系统包（**需要 sudo**）：

```bash
# Rune 构建与运行的核心依赖
sudo apt-get update
sudo apt-get install -y \
    pkg-config \
    libxkbcommon-dev \
    libwayland-dev \
    libxkbcommon-x11-0 \
    mesa-vulkan-drivers

# 以下按需安装：
#   vulkan-tools  排查 Vulkan/驱动问题
#   libfuse2      AppImage 运行时依赖
#   python3       运行 scripts/gen-icons.py 生成图标
```

> `sudo ./scripts/bootstrap.sh` 封装了上面的核心依赖；加 `--with-build-tools` 会一并安装可选的 `cmake` / `clang`（wgpu/naga 编译需要时）。

如果暂时拿不到 root 权限、只缺 `libxkbcommon-dev` / `libwayland-dev` 这类**开发包**（运行库 `.so.0` 在就行），
可以用 `scripts/link-shim.sh` 在 `/tmp` 造一批符号链接临时绕过：

```bash
./scripts/link-shim.sh          # 生成垫片并打印 export 指令
./scripts/dev.sh build -p frp-gui-linux   # dev.sh 会自动 source 垫片
```

垫片只影响本机开发，**正式打包请先装齐 apt 依赖**。
装齐之后 `scripts/link-shim.sh` 会自动判定「无需垫片」，并且**不再改动 `RUSTFLAGS`**，
构建完全走系统的默认链接路径。

## 构建与运行

```bash
# 开发构建
./scripts/dev.sh build -p frp-gui-linux
./scripts/dev.sh test -p frpc-ctl      # 库单测

# 运行
./target/debug/frp-gui-linux

# 发布构建
./scripts/dev.sh build --release -p frp-gui-linux
```

### 无头渲染（验收用）

Rune 自带截图 / 元素树 / 脚本工具，不需要显示器：

```bash
./target/debug/frp-gui-linux --snap /tmp/overview.png --tree /tmp/tree.json
./target/debug/frp-gui-linux --scene demo --snap /tmp/demo.png   # 带示例数据的界面
```

> 这些是 Rune 的工具开关，**只有 debug 构建认**（release 构建不解析命令行里的 Rune 参数，
> 这是 Rune 的设计，用来减小产物体积）。验收请用 `target/debug/frp-gui-linux`。

界面里的关键控件都带 `key`（`btn-start`、`btn-save-tunnel`、`nav-隧道` …），
可以用 Rune 的脚本无头驱动真实交互：

```bash
cat > /tmp/script.json <<'EOF'
[
  { "t": 0.5, "type": "click", "key": "btn-start" },
  { "t": 1.5, "type": "click", "key": "nav-隧道" },
  { "t": 2.0, "type": "click", "key": "btn-toggle-tunnel-form" },
  { "t": 2.4, "type": "click", "key": "tn-name" },
  { "t": 2.6, "type": "type", "text": "web" },
  { "t": 3.0, "type": "click", "key": "btn-save-tunnel" }
]
EOF
./target/debug/frp-gui-linux --script /tmp/script.json --at 8 --snap /tmp/after.png
```

### 本地端到端验收

起一个本地 frps，用真实 GUI 脚本点一遍「启动 → 添加隧道 → 保存」，
再校验 store 文件、`frpc verify` 和 admin API：

```bash
FRP_BIN_DIR=/tmp/frp-e2e ./scripts/e2e-local.sh
```

需要 `frpc` / `frps` 二进制（默认找 `/tmp/frp-e2e`，可用 `FRP_BIN_DIR` 指定）。
另有不依赖 frps 的无头界面回归（表单校验、重名/重复服务器拦截、删除确认与持久化）：

```bash
bash scripts/ui-regression.sh
```

库层面还有一条集成测试（起 frps + frpc，验证 store API 热生效）：

```bash
FRP_BIN_DIR=/tmp/frp-e2e ./scripts/dev.sh test -p frpc-ctl --test e2e
```

## 使用

1. **服务器** 页 → 「+ 添加服务器」，填 frps 地址、端口、token（地址、端口、新增时的 Token 为必填，必填项带红色星号，提交时校验）。
   - 列表里可点「编辑」修改已配置的服务器；点「删除」会先弹出二次确认，确认后停止该服务器的 frpc 并删除其配置、Token 与隧道，历史日志保留。
   - token 存在系统钥匙串（gnome-keyring / KWallet 等 Secret Service）；机器上没有 Secret Service 时自动降级为 `~/.config/frp-gui-linux/credentials.json`（0600）。
2. **概览** 页 → 「启动」。状态从「连接中」变成「已连接」即表示 frpc 已连上 frps。
3. **隧道** 页 → 「+ 添加隧道」，填名称、本地端口、公网端口（http/https 用子域名；必填项随代理类型不同，提交时校验）。
   保存后隧道立刻生效，不用重启 frpc；列表里可点「编辑」修改（隧道名称为主键，不可改）、点「删除」需二次确认后才生效。
4. **日志** 页看本次 frpc 实时输出；切到「归档日志」可按天查看归档日志，并设置保留天数。
5. **检查更新**：侧边栏底部显示当前版本（如 `v0.1.5`），点「检查更新」查询 GitHub Release；有新版本时弹窗展示更新说明，点「立即更新」按当前运行方式下载更新包：deb 版弹出管理员授权窗口安装，AppImage 版直接替换当前文件，完成后按提示重启应用。deb 也可以手动安装：`sudo dpkg -i ~/.local/share/frp-gui-linux/updates/frp-gui-linux_<版本>_<架构>.deb`。

deb 包已随包携带与版本匹配的 frpc（装在 `/usr/lib/frp-gui-linux/frpc`，不进 PATH，
不会和系统自带的 `frpc` 命令冲突），安装后即可直接启动。
其他运行方式下，frpc 会依次在随包位置、`~/.local/share/frp-gui-linux/bin/`、系统 PATH 中查找，
都没有时才从官方 release 下载（带 sha256 校验）。

## 数据位置

| 内容 | 路径 |
| --- | --- |
| 应用配置（服务器、隧道） | `~/.config/frp-gui-linux/app.json` |
| 凭据（钥匙串不可用时） | `~/.config/frp-gui-linux/credentials`（0600） |
| 每台服务器生成的 frpc 配置 | `~/.config/frp-gui-linux/servers/<id>/frpc.toml`（0600） |
| frpc store 文件 | `~/.config/frp-gui-linux/servers/<id>/store.json` |
| 归档日志（按天一份） | `~/.local/share/frp-gui-linux/logs/<id>/<YYYYMMDD>.log` |
| 下载的 frpc 二进制 | `~/.local/share/frp-gui-linux/bin/<版本>/frpc` |
| 下载中的临时文件（断点续传用） | `~/.local/share/frp-gui-linux/download/` |
| 下载的应用更新包 | `~/.local/share/frp-gui-linux/updates/` |
| 开机自启单元 | `~/.config/systemd/user/frp-gui-linux.service` |

## 开机自启

概览页「偏好设置」里的「开机自启」开关会写一个 `systemd --user` 单元并 `systemctl --user enable`，
**不需要 sudo**，也不依赖图形登录项。

运行状态会记录在 `app.json` 的 `last_running_server`：应用（含开机自启、更新后重启）启动时，
若该服务器仍存在则自动启动 frpc；用户主动点「停止」会清除该记录，下次启动不再自动启动。

## 打包

```bash
./scripts/package-deb.sh          # → target/deb/frp-gui-linux_<版本>_<架构>.deb
./scripts/package-appimage.sh     # → target/appimage/frp-gui-linux-<版本>-x86_64.AppImage
```

安装 deb：

```bash
sudo dpkg -i target/deb/frp-gui-linux_0.1.5_amd64.deb
```

AppImage 脚本需要 `appimagetool`，它会自动下载到 `~/.cache/frp-gui-linux/`；下载失败时脚本会给出下载地址。
另外 **AppImage 运行时需要 FUSE**（`sudo apt-get install libfuse2`），没有 FUSE 的机器上
可以用 `--appimage-extract` 解开后直接跑里面的 `AppRun`。
GitHub Release 会同时上传 deb 与 AppImage 产物。

## 仓库结构

```
Cargo.toml              workspace + Rune 的 git pin 与 [patch.crates-io]
RUNE_REV                锁定的 Rune 提交
scripts/
  bootstrap.sh          安装系统依赖（需要 sudo）
  dev.sh                统一入口：source 链接垫片后执行 cargo
  link-shim.sh          缺开发包时的临时符号链接垫片
  check-rune-pins.sh    校验 [patch.crates-io] 与 Rune 上游一致
  gen-icons.py          生成应用图标 PNG
  e2e-local.sh          本地端到端验收（frps + 脚本驱动 GUI）
  package-deb.sh        打 deb
  package-appimage.sh   打 AppImage
assets/                 图标（SVG + 各尺寸 PNG）
packaging/              deb 元数据与 desktop 文件
crates/
  frpc-ctl/             与 UI 无关的 frpc 控制库
    src/model.rs        数据模型与序列化
    src/config.rs       frpc.toml 渲染与原子写
    src/binary.rs       frpc 下载与 sha256 校验
    src/credentials.rs  凭据文件存取
    src/logs.rs         日志缓冲、订阅与按天归档
    src/process.rs      子进程管理（进程组，退出即回收）
    src/admin.rs        frpc admin API 客户端
    src/store.rs        store API / store 文件
    src/paths.rs        路径约定
    src/update.rs       应用自身更新（GitHub Release 查询、deb 下载与安装）
  frp-gui-linux/              Rune 界面
    src/main.rs         入口：AppSpec、托盘线程
    src/state.rs        应用状态 + 运行时控制器
    src/validation.rs   服务器与隧道表单校验规则
    src/views.rs        四个页面的渲染
    src/ansi.rs         frpc 日志 ANSI 颜色解析
    src/tray.rs         系统托盘
```

## 已知限制

- 同一时间只运行一台服务器的 frpc（多台服务器可分别配置，切换启动）。
- 不含证书管理：https 隧道走 frps 侧已有的域名与证书。
- frp v0.72 的 frpc metricsServer 只暴露 Go 运行时指标（内存、goroutine 等），不提供按隧道或总流量计数；界面已采集并展示运行时指标，并在指标中出现 `traffic_in` / `traffic_out` 时展示流量。
- AppImage 需要联网下载 `appimagetool`；离线环境建议用 deb。
