#!/bin/bash
# tools/e2e.sh -- R4: user-perspective end-to-end test (8 scenarios)
# Usage: bash tools/e2e.sh --bin <path-to-file-shell> [--port-local 8765] [--port-ext 8766]
# Scenarios: 1) ext 2MB single-chunk  2) ext 12MB chunked  3) local 2MB single-shot
#            4) wrong SHA rollback  5) ext /api/upload 404  6) download token replay
#            7) 4 sessions quota  8) PIN change log no old PIN
set -euo pipefail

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
EXT_IP=$(curl -sf "http://127.0.0.1:$PORT_LOCAL/api/info" | python3 -c 'import sys,json;print(json.load(sys.stdin)["ips"][0])')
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
    -F "chunk=@$RT/s1.bin;filename=p0" \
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
        -F "index=$i" -F "total=6" -F "chunk=@$RT/p$i;filename=p$i" \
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
    -F "request=$RID" -F "files=@$RT/s3.bin;filename=s3.bin" \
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
    -F "index=0" -F "total=1" -F "chunk=@$RT/s4.bin;filename=p0" \
    "http://127.0.0.1:$PORT_LOCAL/api/upload/chunk" >/dev/null
CONF=$(curl -sf -X POST -H "x-pin: $PIN" -H 'content-type: application/json' \
    -d "{\"request_id\":\"$RID\",\"accept\":true}" "http://127.0.0.1:$PORT_LOCAL/api/upload/confirm")
if echo "$CONF" | python3 -c 'import sys,json;d=json.load(sys.stdin);exit(0 if d.get("ok")==False else 1)' \
    && [ -z "$(ls -A "$DL" 2>/dev/null)" ]; then
    pass "s4: wrong SHA -> rollback, downloads empty"
else
    fail "s4: wrong SHA did not roll back"
fi

# ---- Scenario 5: external POST /api/upload -> 404 (boundary) ----
CODE=$(curl -s -o /dev/null -w "%{http_code}" -X POST -H "x-pin: $PIN" \
    -F "request=test" -F "files=@$RT/s1.bin;filename=x.bin" \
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
    -F "index=0" -F "total=1" -F "sha256=$SHA6" -F "chunk=@$RT/s6.bin;filename=p0" \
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
    -F "index=0" -F "total=1" -F "sha256=$QSHA" -F "chunk=@$RT/q3.bin;filename=p0" \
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
    echo "ALL 8 SCENARIOS PASS"
    exit 0
else
    echo "SOME SCENARIOS FAILED"
    exit 1
fi
