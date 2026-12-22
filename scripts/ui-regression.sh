#!/usr/bin/env bash
# 无头界面回归：不依赖 frps，用 Rune 的 --script 驱动真实 GUI 验证表单与持久化。
#
# 覆盖：
#   1. 新增隧道 → 写入 store.json 与 app.json
#   2. 新增重名隧道 → 被拒绝，原隧道不被覆盖，界面给出错误提示
#   3. 新增同地址端口服务器 → 被拒绝，已有服务器与隧道保留
#   4. 删除隧道（二次确认）→ 从 store.json 与 app.json 移除
#
# 用法：./scripts/ui-regression.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

WORK="$(mktemp -d /tmp/frp-gui-linux-ui-XXXXXX)"
cleanup() {
    rm -rf "$WORK" || true
}
trap cleanup EXIT

if [ ! -x target/debug/frp-gui-linux ]; then
    echo "==> 构建 frp-gui-linux"
    ./scripts/dev.sh build -p frp-gui-linux
fi

export XDG_CONFIG_HOME="$WORK/config"
export XDG_DATA_HOME="$WORK/data"
CFG_DIR="$XDG_CONFIG_HOME/frp-gui-linux"
mkdir -p "$CFG_DIR"

# 与 ServerInstance::derive_id("127.0.0.1", 7000) 一致，用于验证重复服务器拦截。
SERVER_ID="91dfcee94b15723b"
cat > "$CFG_DIR/app.json" <<EOF
{
  "servers": [
    {
      "id": "$SERVER_ID",
      "name": "冒烟 frps",
      "serverAddr": "127.0.0.1",
      "serverPort": 7000,
      "transport_protocol": "tcp",
      "transportTls": true,
      "loginFailExit": false,
      "admin_port": 17400,
      "metrics_port": 0,
      "tunnels": []
    }
  ],
  "autoReconnect": true
}
EOF
cat > "$CFG_DIR/credentials" <<EOF
{ "tokens": { "$SERVER_ID": "smoke-token" } }
EOF
chmod 600 "$CFG_DIR/credentials"

STORE="$CFG_DIR/servers/$SERVER_ID/store.json"
APP="$CFG_DIR/app.json"
fail=0

check() {
    local desc="$1"
    shift
    if "$@"; then
        echo "==> OK：$desc"
    else
        echo "!! $desc" >&2
        fail=1
    fi
}

# ---- 第一轮：新增隧道 + 重名拒绝 ----
cat > "$WORK/script-add.json" <<'EOF'
[
  { "t": 0.5, "type": "click", "key": "nav-隧道" },
  { "t": 1.0, "type": "click", "key": "btn-toggle-tunnel-form" },
  { "t": 1.3, "type": "click", "key": "tn-name" },
  { "t": 1.5, "type": "type", "text": "web" },
  { "t": 2.0, "type": "click", "key": "tn-lport" },
  { "t": 2.2, "type": "type", "text": "8080" },
  { "t": 2.7, "type": "click", "key": "tn-rport" },
  { "t": 2.9, "type": "type", "text": "18080" },
  { "t": 3.5, "type": "click", "key": "btn-save-tunnel" },
  { "t": 4.0, "type": "click", "key": "btn-toggle-tunnel-form" },
  { "t": 4.3, "type": "click", "key": "tn-name" },
  { "t": 4.5, "type": "type", "text": "web" },
  { "t": 5.0, "type": "click", "key": "tn-lport" },
  { "t": 5.2, "type": "type", "text": "9090" },
  { "t": 5.7, "type": "click", "key": "tn-rport" },
  { "t": 5.9, "type": "type", "text": "19090" },
  { "t": 6.5, "type": "click", "key": "btn-save-tunnel" }
]
EOF

echo "==> 第一轮：新增隧道与重名拦截"
./target/debug/frp-gui-linux --script "$WORK/script-add.json" --at 7.5 \
    --tree "$WORK/tree-add.json" --snap "$WORK/after-add.png" >/dev/null 2>&1 || true

check "隧道已写入 store.json" python3 - "$STORE" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
proxies = data["proxies"]
assert len(proxies) == 1, proxies
p = proxies[0]
assert p["name"] == "web" and p["localPort"] == 8080 and p["remotePort"] == 18080, p
PY

check "重名隧道未覆盖原隧道（app.json）" python3 - "$APP" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
tunnels = data["servers"][0]["tunnels"]
assert len(tunnels) == 1, tunnels
t = tunnels[0]
assert t["name"] == "web" and t["localPort"] == 8080 and t["remotePort"] == 18080, t
PY

check "界面出现重名错误提示" grep -q "隧道名称已存在" "$WORK/tree-add.json"

# ---- 第二轮：重复服务器拒绝（且不丢已有隧道） ----
cat > "$WORK/script-dup-server.json" <<'EOF'
[
  { "t": 0.5, "type": "click", "key": "nav-服务器" },
  { "t": 0.9, "type": "click", "key": "btn-toggle-server-form" },
  { "t": 1.2, "type": "click", "key": "srv-name" },
  { "t": 1.4, "type": "type", "text": "重复服务器" },
  { "t": 2.2, "type": "click", "key": "srv-addr" },
  { "t": 2.4, "type": "type", "text": "127.0.0.1" },
  { "t": 3.2, "type": "click", "key": "srv-port" },
  { "t": 3.4, "type": "type", "text": "7000" },
  { "t": 4.0, "type": "click", "key": "srv-token" },
  { "t": 4.2, "type": "type", "text": "smoke-token" },
  { "t": 5.0, "type": "click", "key": "btn-save-server" }
]
EOF

echo "==> 第二轮：重复服务器拦截"
./target/debug/frp-gui-linux --script "$WORK/script-dup-server.json" --at 6 \
    --tree "$WORK/tree-dup-server.json" >/dev/null 2>&1 || true

check "未新增重复服务器且保留原有隧道" python3 - "$APP" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
servers = data["servers"]
assert len(servers) == 1, servers
tunnels = servers[0]["tunnels"]
assert len(tunnels) == 1 and tunnels[0]["name"] == "web", tunnels
PY

check "界面出现重复服务器错误提示" grep -q "该地址与端口的服务器已存在" "$WORK/tree-dup-server.json"

# ---- 第三轮：删除隧道（二次确认） ----
cat > "$WORK/script-delete.json" <<'EOF'
[
  { "t": 0.5, "type": "click", "key": "nav-隧道" },
  { "t": 1.0, "type": "click", "key": "btn-tunnel-delete-web" },
  { "t": 1.5, "type": "click", "key": "btn-confirm-delete" }
]
EOF

echo "==> 第三轮：删除隧道"
./target/debug/frp-gui-linux --script "$WORK/script-delete.json" --at 3 \
    --tree "$WORK/tree-delete.json" >/dev/null 2>&1 || true

check "隧道已从 store.json 移除" python3 - "$STORE" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
assert data["proxies"] == [], data
PY

check "隧道已从 app.json 移除" python3 - "$APP" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))
assert data["servers"][0]["tunnels"] == [], data
PY

if [ -f "$WORK/after-add.png" ]; then
    cp "$WORK/after-add.png" /tmp/frp-gui-linux-ui-regression.png
    echo "==> 截图：/tmp/frp-gui-linux-ui-regression.png"
fi

exit "$fail"
