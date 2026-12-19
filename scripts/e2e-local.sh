#!/usr/bin/env bash
# 本地端到端验收：起一个 frps，用真实 GUI 脚本点一遍「启动 + 添加隧道」。
#
#   ./scripts/e2e-local.sh
#
# 前置：
#   - frpc / frps 二进制（默认找 /tmp/frp-e2e，或用 FRP_BIN_DIR 指定）
#   - 已构建出 target/debug/frp-gui-linux
#
# 这个脚本只做本地验证，不改动用户的正式配置：
# 应用配置被临时指向 XDG_CONFIG_HOME 下的临时目录，跑完即删。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BIN_DIR="${FRP_BIN_DIR:-/tmp/frp-e2e}"
FRPC="$BIN_DIR/frpc"
FRPS="$BIN_DIR/frps"
WORK="$(mktemp -d /tmp/frp-gui-linux-e2e-XXXXXX)"
FRPS_PORT=17700
ADMIN_PORT=17712
TOKEN="e2e-token"

# 挑两个空闲端口，避免撞上别的 frps/frpc。
pick_port() {
    python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
}
FRPS_PORT="$(pick_port)"
ADMIN_PORT="$(pick_port)"
REMOTE_PORT="$(pick_port)"
while [ "$ADMIN_PORT" = "$FRPS_PORT" ] || [ "$REMOTE_PORT" = "$FRPS_PORT" ] || [ "$REMOTE_PORT" = "$ADMIN_PORT" ]; do
    ADMIN_PORT="$(pick_port)"
    REMOTE_PORT="$(pick_port)"
done

cleanup() {
    if [ -n "${FRPC_PID:-}" ]; then kill "$FRPC_PID" 2>/dev/null || true; fi
    if [ -n "${FRPS_PID:-}" ]; then kill "$FRPS_PID" 2>/dev/null || true; fi
    # 上一次跑剩下的孤儿 frpc 也要收掉，否则会占着 admin 端口。
    pkill -f "servers/e2e-local/frpc.toml" 2>/dev/null || true
    rm -rf "$WORK" || true
}
trap cleanup EXIT

if [ ! -x "$FRPC" ] || [ ! -x "$FRPS" ]; then
    echo "缺少 frpc / frps 二进制。先准备好，或者设 FRP_BIN_DIR 指向解包后的目录。" >&2
    echo "例如：mkdir -p /tmp/frp-e2e && tar xzf frp_0.72.0_linux_amd64.tar.gz -C /tmp/frp-e2e --strip-components=1" >&2
    exit 1
fi

if [ ! -x target/debug/frp-gui-linux ]; then
    echo "==> 构建 frp-gui-linux"
    ./scripts/dev.sh build -p frp-gui-linux
fi

# ---- 起 frps ----
cat > "$WORK/frps.toml" <<EOF
bindAddr = "127.0.0.1"
bindPort = $FRPS_PORT
auth.method = "token"
auth.token = "$TOKEN"
log.level = "info"
EOF
"$FRPS" -c "$WORK/frps.toml" > "$WORK/frps.log" 2>&1 &
FRPS_PID=$!
for _ in $(seq 1 50); do
    if ss -ltn 2>/dev/null | grep -q ":$FRPS_PORT "; then break; fi
    sleep 0.2
done
ss -ltn 2>/dev/null | grep -q ":$FRPS_PORT " || { echo "frps 没起来"; cat "$WORK/frps.log"; exit 1; }
echo "==> frps 已监听 127.0.0.1:$FRPS_PORT"

# ---- 临时应用配置 ----
export XDG_CONFIG_HOME="$WORK/config"
export XDG_DATA_HOME="$WORK/data"
mkdir -p "$XDG_CONFIG_HOME/frp-gui-linux" "$XDG_DATA_HOME/frp-gui-linux/bin/0.72.0"
cp "$FRPC" "$XDG_DATA_HOME/frp-gui-linux/bin/0.72.0/frpc"
cat > "$XDG_CONFIG_HOME/frp-gui-linux/app.json" <<EOF
{
  "servers": [
    {
      "id": "e2e-local",
      "name": "本地 frps",
      "serverAddr": "127.0.0.1",
      "serverPort": $FRPS_PORT,
      "transport_protocol": "tcp",
      "transportTls": true,
      "loginFailExit": false,
      "admin_port": $ADMIN_PORT,
      "metrics_port": 0,
      "tunnels": []
    }
  ],
  "autoReconnect": true
}
EOF
cat > "$XDG_CONFIG_HOME/frp-gui-linux/credentials" <<EOF
{
  "tokens": {
    "e2e-local": "$TOKEN"
  }
}
EOF
chmod 600 "$XDG_CONFIG_HOME/frp-gui-linux/credentials"

# ---- 用脚本驱动 GUI ----
cat > "$WORK/script.json" <<EOF
[
  { "t": 0.5, "type": "click", "key": "btn-start" },
  { "t": 1.5, "type": "click", "key": "nav-隧道" },
  { "t": 2.0, "type": "click", "key": "btn-toggle-tunnel-form" },
  { "t": 2.4, "type": "click", "key": "tn-name" },
  { "t": 2.6, "type": "type", "text": "gui-web" },
  { "t": 3.0, "type": "click", "key": "tn-lport" },
  { "t": 3.2, "type": "type", "text": "9003" },
  { "t": 3.6, "type": "click", "key": "tn-rport" },
  { "t": 3.8, "type": "type", "text": "$REMOTE_PORT" },
  { "t": 4.2, "type": "click", "key": "btn-save-tunnel" }
]
EOF

echo "==> 无头驱动 GUI"
# 跑之前先收掉上一轮遗留的 frpc（它会占着 admin 端口，让本轮启动失败）。
pkill -f "servers/e2e-local/frpc.toml" 2>/dev/null || true
sleep 0.5
./target/debug/frp-gui-linux --script "$WORK/script.json" --at 8 --snap "$WORK/shot.png" >/dev/null 2>&1 || true

# ---- 校验 ----
fail=0
CFG="$XDG_CONFIG_HOME/frp-gui-linux/servers/e2e-local/frpc.toml"
STORE="$XDG_CONFIG_HOME/frp-gui-linux/servers/e2e-local/store.json"

if [ -f "$STORE" ] && grep -q '"name": "gui-web"' "$STORE"; then
    echo "==> OK：隧道已写入 store 文件"
else
    echo "!! 隧道没有写进 store 文件" >&2
    fail=1
fi

if [ -f "$CFG" ]; then
    echo "==> OK：应用生成了 frpc.toml"
else
    echo "!! 没有生成 frpc.toml" >&2
    fail=1
fi

# GUI 退出时会把自己拉起的 frpc 收掉（不留孤儿进程），
# 所以这里用应用生成的配置手工再起一次，验证配置和 store 文件 frpc 都认。
if [ -f "$CFG" ]; then
    if "$FRPC" verify -c "$CFG" > "$WORK/verify.log" 2>&1; then
        echo "==> OK：frpc verify 通过（配置与 store 文件合法）"
    else
        echo "!! frpc verify 没通过：" >&2
        cat "$WORK/verify.log" >&2
        fail=1
    fi

    PW="$(sed -n 's/^webServer.password = "\(.*\)"$/\1/p' "$CFG")"
    # GUI 退出时给 frpc 发的是 SIGTERM，等它真正把端口放开再起第二个。
    for _ in $(seq 1 60); do
        if ! ss -ltn 2>/dev/null | grep -q ":$ADMIN_PORT "; then break; fi
        sleep 0.2
    done
    "$FRPC" -c "$CFG" > "$WORK/frpc-manual.log" 2>&1 &
    FRPC_PID=$!
    for _ in $(seq 1 60); do
        if curl -sf -u "frp-gui-linux:$PW" "http://127.0.0.1:$ADMIN_PORT/api/status" > "$WORK/status.json" 2>/dev/null; then
            break
        fi
        sleep 0.2
    done
    if [ -s "$WORK/status.json" ]; then
        echo "==> OK：admin API 可用，状态：$(cat "$WORK/status.json")"
        if grep -q 'gui-web' "$WORK/status.json"; then
            echo "==> OK：隧道已由 frpc 加载并生效"
        else
            echo "!! 隧道没有出现在 /api/status 里" >&2
            echo "--- store.json ---" >&2
            cat "$STORE" >&2
            echo "--- frpc 日志 ---" >&2
            cat "$WORK/frpc-manual.log" >&2
            fail=1
        fi
    else
        echo "!! admin API 无应答：" >&2
        cat "$WORK/frpc-manual.log" >&2
        fail=1
    fi
fi

if [ -f "$WORK/shot.png" ]; then
    cp "$WORK/shot.png" /tmp/frp-gui-linux-e2e.png
    echo "==> 截图：/tmp/frp-gui-linux-e2e.png"
fi

exit "$fail"
