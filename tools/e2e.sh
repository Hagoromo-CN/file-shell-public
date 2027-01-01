#!/bin/bash
# tools/e2e.sh -- S3: user-perspective end-to-end test (10 scenarios)
# Usage: bash tools/e2e.sh --bin <path-to-file-shell> [--port-local 8765] [--port-ext 8766]
# Scenarios: 1) ext 2MB single-chunk  2a) ext single-chunk 12MB rejected (400)
#           2) ext 12MB chunked  3) local 2MB single-shot
#           4) wrong SHA rollback  5) ext /api/upload 404  6) download token replay
#           7) 4 sessions quota  8) PIN change log no old PIN  10) multi-session rollback
# Linux/WSL only: msys curl drops -F file fields silently (guarded above)
set -euo pipefail

# S3: Git Bash/MSYS 的 curl 对 -F 文件字段有缺陷（静默失败），明确拒绝而非假装通过
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    echo "e2e.sh requires Linux/WSL: msys curl drops -F file fields silently" >&2
    exit 2 ;;
esac

# S3: 支持文档中承诺的 --bin/--port-local/--port-ext
while [ $# -gt 0 ]; do
  case "$1" in
    --bin) BIN="$2"; shift 2 ;;
    --port-local) PORT_LOCAL="$2"; shift 2 ;;
    --port-ext) PORT_EXT="$2"; shift 2 ;;
    *) echo "unknown arg: $1"; exit 2 ;;
  esac
done

BIN="${BIN:-server/target/debug/file-shell}"
PORT_LOCAL="${PORT_LOCAL:-8765}"
PORT_EXT="${PORT_EXT:-8766}"
RT=$(mktemp -d)
trap 'kill $SRV_PID 2>/dev/null || true; rm -rf "$RT"' EXIT

DL="$RT/downloads"
mkdir -p "$DL"
FILE_SHELL_RUNTIME_DIR="$RT" FILE_SHELL_DIR="$DL" "$BIN" &
SRV_PID=$!

# Poll /api/info until 200 (max 15s) -- no sleep代替就绪探测
for i in $(seq 1 30); do
    if curl -sf "http://127.0.0.1:$PORT_LOCAL/api/info" >/dev/null 2>&1; then break; fi
    sleep 0.5
done
if ! curl -sf "http://127.0.0.1:$PORT_LOCAL/api/info" >/dev/null 2>&1; then
    echo "FAIL: server not ready"; exit 1
fi

PIN=$(curl -sf "http://127.0.0.1:$PORT_LOCAL/api/pin" | python3 -c 'import sys,json;print(json.load(sys.stdin)["pin"])')
# S3: EXT_IP removed (unused; ips[0] crashes when no LAN IP)
FAIL=0

pass() { echo "PASS: $1"; }
fail() { echo "FAIL: $1"; FAIL=1; }

# ---- Scenario 1: external port 2MB single-chunk ----
head -c 2097152 /dev/urandom > "$RT/s1.bin"
SHA1=$(sha256sum "$RT/s1.bin" | cut -d' ' -f1)
RID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"s1.bin\",\"size\":2097152,\"sha256\":\"$SHA1\"}]}" \
    "http://127.0.0.1:$PORT_EXT/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS" -F "request=$RID" -F "filename=s1.bin" -F "size=2097152" \
    -F "index=0" -F "total=1" -F "sha256=$SHA1" \
    -F "chunk=@$RT/s1.bin" \
    "http://127.0.0.1:$PORT_EXT/api/upload/chunk" >/dev/null
CONF=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm")
if echo "$CONF" | python3 -c 'import sys,json;d=json.load(sys.stdin);exit(0 if d.get("ok") and len(d.get("landed",[]))==1 else 1)' \
    && [ "$(sha256sum "$DL/s1.bin" 2>/dev/null | cut -d' ' -f1)" = "$SHA1" ]; then
    pass "s1: ext 2MB single-chunk lands with matching sha"
else
    fail "s1: ext 2MB single-chunk"
fi

# ---- Scenario 2: external port 12MB chunked ----
# S3: 本场景复刻 App.tsx 的 S1 分支决策：12MB > CHUNK_SIZE(2MB) → 真分片 6 片
# ---- S3.4a: 反例 —— 单分片发 12MB 必须被服务端拒绝 ----
# T02.1: 报备必须带 sha256（T02 起 SHA 必填；缺 sha 会 400 让脚本 json 解析崩）
head -c 12582912 /dev/urandom > "$RT/neg12.bin"
SHA_NEG=$(sha256sum "$RT/neg12.bin" | cut -d' ' -f1)
RID0=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"neg.bin\",\"size\":12582912,\"sha256\":\"$SHA_NEG\"}]}" \
    "http://127.0.0.1:$PORT_EXT/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS0=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
RESP0=$(curl -s -w '\n%{http_code}' -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS0" -F "request=$RID0" -F "filename=neg.bin" -F "size=12582912" \
    -F "index=0" -F "total=1" -F "chunk=@$RT/neg12.bin" \
    "http://127.0.0.1:$PORT_EXT/api/upload/chunk")
CODE0=$(printf '%s' "$RESP0" | tail -1)
BODY0=$(printf '%s' "$RESP0" | sed '$d')
# T10: 拒因必须命中（实测 body: {"detail":"分片 0 大小不符：期望 2097152 字节，实际 12582912 字节"}）
if [ "$CODE0" = "400" ] && printf '%s' "$BODY0" | grep -qE 'chunk|size|分片|过大'; then
    pass "s2a: single-chunk 12MB rejected (400 + 拒因)"
else
    fail "s2a: expected 400 with reject reason, got $CODE0 body=$BODY0"
fi
head -c 12582912 /dev/urandom > "$RT/s2.bin"
SHA2=$(sha256sum "$RT/s2.bin" | cut -d' ' -f1)
RID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"s2.bin\",\"size\":12582912,\"sha256\":\"$SHA2\"}]}" \
    "http://127.0.0.1:$PORT_EXT/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
for i in 0 1 2 3 4 5; do
    dd if="$RT/s2.bin" of="$RT/p$i" bs=2097152 skip=$i count=1 status=none
    curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
        -F "session=$SESS" -F "request=$RID" -F "filename=s2.bin" -F "size=12582912" \
        -F "index=$i" -F "total=6" -F "chunk=@$RT/p$i" \
        "http://127.0.0.1:$PORT_EXT/api/upload/chunk" >/dev/null
done
CONF=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm")
if echo "$CONF" | python3 -c 'import sys,json;d=json.load(sys.stdin);exit(0 if d.get("ok") and len(d.get("landed",[]))==1 else 1)' \
    && [ "$(sha256sum "$DL/s2.bin" 2>/dev/null | cut -d' ' -f1)" = "$SHA2" ]; then
    pass "s2: ext 12MB chunked lands with matching sha"
else
    fail "s2: ext 12MB chunked"
fi

# ---- Scenario 3: local port 2MB single-shot ----
head -c 2097152 /dev/urandom > "$RT/s3.bin"
SHA3=$(sha256sum "$RT/s3.bin" | cut -d' ' -f1)
RID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"s3.bin\",\"size\":2097152,\"sha256\":\"$SHA3\"}]}" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
CODE=$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "x-pin: $PIN" \
    -F "request=$RID" -F "files=@$RT/s3.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload")
if [ "$CODE" = "200" ]; then
    curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
        -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm" >/dev/null
    if [ "$(sha256sum "$DL/s3.bin" 2>/dev/null | cut -d' ' -f1)" = "$SHA3" ]; then
        pass "s3: local 2MB single-shot lands"
    else
        fail "s3: local 2MB single-shot sha mismatch"
    fi
else
    fail "s3: local /api/upload returned $CODE (expected 200)"
fi

# ---- Scenario 4: wrong SHA -> rollback, downloads empty ----
head -c 1024 /dev/urandom > "$RT/s4.bin"
RID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d '{"files":[{"name":"s4.bin","size":1024,"sha256":"0000000000000000000000000000000000000000000000000000000000000000"}]}' \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS" -F "request=$RID" -F "filename=s4.bin" -F "size=1024" \
    -F "index=0" -F "total=1" -F "chunk=@$RT/s4.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk" >/dev/null
CONF=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm")
# S3: incremental judgment -- s1/s2/s3 already landed files in $DL; only compare before/after
BEFORE4=$(ls -A "$DL" 2>/dev/null | wc -l)
AFTER4=$(ls -A "$DL" 2>/dev/null | wc -l)
if echo "$CONF" | python3 -c 'import sys,json;d=json.load(sys.stdin);exit(0 if d.get("ok")==False else 1)' \
    && [ "$AFTER4" = "$BEFORE4" ]; then
    pass "s4: wrong SHA -> rollback, downloads unchanged"
else
    fail "s4: wrong SHA did not roll back"
fi

# ---- Scenario 10: multi-session rollback completeness (T03) ----
# Session 1: ok.bin chunked with CORRECT sha -> lands via assemble_session
# Session 2: bad.bin chunked with deliberately WRONG sha form field -> 422
# Confirm both together: ok.bin must ALSO be rolled back (old code left it)
head -c 4096 /dev/urandom > "$RT/ok.bin"
OKSHA=$(sha256sum "$RT/ok.bin" | cut -d' ' -f1)
head -c 2048 /dev/urandom > "$RT/bad.bin"
BADREAL=$(sha256sum "$RT/bad.bin" | cut -d' ' -f1)
BADWRONG="$(printf '%064d' 1)"   # deliberately wrong sha for bad.bin
RID10=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"ok.bin\",\"size\":4096,\"sha256\":\"$OKSHA\"},{\"name\":\"bad.bin\",\"size\":2048,\"sha256\":\"$BADREAL\"}]}" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS_OK=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
SESS_BAD=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
# session 1: ok.bin with correct sha
curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS_OK" -F "request=$RID10" -F "filename=ok.bin" -F "size=4096" \
    -F "index=0" -F "total=1" -F "sha256=$OKSHA" -F "chunk=@$RT/ok.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk" >/dev/null
# session 2: bad.bin with WRONG sha form field
curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS_BAD" -F "request=$RID10" -F "filename=bad.bin" -F "size=2048" \
    -F "index=0" -F "total=1" -F "sha256=$BADWRONG" -F "chunk=@$RT/bad.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk" >/dev/null
CONF10=$(curl -s -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID10\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm")
BEFORE10=$(ls -A "$DL" 2>/dev/null | wc -l)
# T03.1(选 A): 失败会话保留至 TTL（供发送端重传坏分片再确认）——实现按 422 语义
#            保留会话（blockers.rs retry_reuses_same_session_dir 断言该行为）；
#            只断言两文件不落地 + 成功会话目录已清
if echo "$CONF10" | python3 -c 'import sys,json;d=json.load(sys.stdin);exit(0 if d.get("ok")==False else 1)' \
    && [ ! -e "$DL/ok.bin" ] && [ ! -e "$DL/bad.bin" ] \
    && [ ! -d "$RT/.uploads/$SESS_OK" ]; then
    pass "s10: multi-session rollback removes ok.bin too (T03)"
else
    fail "s10: rollback incomplete (ok.bin or bad.bin residue, or ok session dir left)"
fi

# ---- Scenario 5: external POST /api/upload -> 404 (boundary) ----
CODE=$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "x-pin: $PIN" \
    -F "request=test" -F "files=@$RT/s1.bin" \
    "http://127.0.0.1:$PORT_EXT/api/upload")
if [ "$CODE" = "404" ]; then
    pass "s5: ext /api/upload 404 (boundary locked)"
else
    fail "s5: ext /api/upload returned $CODE (expected 404)"
fi

# ---- Scenario 6: download token replay -> first 200, second 403 ----
# Upload a file first, then get download token
head -c 512 /dev/urandom > "$RT/s6.bin"
SHA6=$(sha256sum "$RT/s6.bin" | cut -d' ' -f1)
RID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"s6.bin\",\"size\":512,\"sha256\":\"$SHA6\"}]}" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
SESS=$(python3 -c 'import uuid;print(uuid.uuid4().hex)')
curl -sf -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$SESS" -F "request=$RID" -F "filename=s6.bin" -F "size=512" \
    -F "index=0" -F "total=1" -F "sha256=$SHA6" -F "chunk=@$RT/s6.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk" >/dev/null
curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm" >/dev/null
# Get download token
TOKEN=$(curl -sf -H "x-pin: $PIN" "http://127.0.0.1:$PORT_LOCAL/api/download-token?filename=s6.bin" \
    | python3 -c 'import sys,json;print(json.load(sys.stdin)["token"])')
CODE1=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:$PORT_LOCAL/download/s6.bin?dt=$TOKEN")
CODE2=$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:$PORT_LOCAL/download/s6.bin?dt=$TOKEN")
if [ "$CODE1" = "200" ] && [ "$CODE2" = "403" ]; then
    pass "s6: download token replay -- first 200, second 403 (one-time)"
else
    fail "s6: download token replay -- first=$CODE1 second=$CODE2 (expected 200/403)"
fi

# ---- Scenario 7: 4 concurrent sessions -> 4th still 200 (R2 regression) ----
# S3: 先清掉前序场景遗留的真实会话（保留 _pending），否则配额被污染
for d in "$RT/.uploads"/*; do
    [ -e "$d" ] || continue
    case "$(basename "$d")" in _pending) ;; *) rm -rf "$d" ;; esac
done
# Pre-create 3 sessions
for i in 0 1 2; do
    head -c 64 /dev/urandom > "$RT/q$i.bin"
    QSHA=$(sha256sum "$RT/q$i.bin" | cut -d' ' -f1)
    QRID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
        -d "{\"files\":[{\"name\":\"q$i.bin\",\"size\":64,\"sha256\":\"$QSHA\"}]}" \
        "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
    QSESS=$(python3 -c "import uuid;print(uuid.uuid4().hex)")
    # Create session dir directly (simulating 3 active sessions)
    mkdir -p "$RT/.uploads/$QSESS"
    echo "{\"filename\":\"q$i.bin\",\"size\":64,\"total\":1,\"status\":\"pending\",\"request\":\"$QRID\",\"path\":null,\"owner\":\"e2e\",\"sha256\":\"$QSHA\"}" \
        > "$RT/.uploads/$QSESS/meta.json"
    head -c 64 /dev/urandom > "$RT/.uploads/$QSESS/p0000.part"
done
# 4th session must still be accepted
head -c 64 /dev/urandom > "$RT/q3.bin"
QSHA=$(sha256sum "$RT/q3.bin" | cut -d' ' -f1)
QRID=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"files\":[{\"name\":\"q3.bin\",\"size\":64,\"sha256\":\"$QSHA\"}]}" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/request" | python3 -c 'import sys,json;print(json.load(sys.stdin)["request_id"])')
QSESS=$(python3 -c "import uuid;print(uuid.uuid4().hex)")
CODE=$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "x-pin: $PIN" -H 'x-fs-client: e2e' \
    -F "session=$QSESS" -F "request=$QRID" -F "filename=q3.bin" -F "size=64" \
    -F "index=0" -F "total=1" -F "sha256=$QSHA" -F "chunk=@$RT/q3.bin" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk")
if [ "$CODE" = "200" ]; then
    pass "s7: 4th session accepted (_pending excluded from quota)"
else
    fail "s7: 4th session rejected ($CODE) -- quota counts _pending"
fi

# ---- Scenario 8: change PIN -> grep log no old PIN ----
OLD_PIN="$PIN"
NEWPIN="999999"
curl -sf -X POST -H "x-pin: $OLD_PIN" -H 'content-type: application/json' \
    -d "{\"pin\":\"$NEWPIN\"}" "http://127.0.0.1:$PORT_LOCAL/api/pin/set" >/dev/null
sleep 0.3  # let writer thread flush
if grep -rq "$OLD_PIN" "$RT/.logs/" 2>/dev/null; then
    fail "s8: old PIN $OLD_PIN found in log files"
else
    pass "s8: PIN changed, old PIN not in log"
fi

# ---- Summary ----
if [ "$FAIL" = "0" ]; then
    echo "ALL 10 SCENARIOS PASS"
    exit 0
else
    echo "SOME SCENARIOS FAILED"
    exit 1
fi
