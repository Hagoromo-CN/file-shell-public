r"""File Shell 自测脚本 —— 验证上传/下载/断点续传/路径防护等链路。

只访问本机 127.0.0.1，不碰外部网络。
用标准库手工拼 multipart 上传，因此不依赖 requests。

用法：
    python tools\selftest.py            # 测默认端口 8765（命令行版）
    python tools\selftest.py 49045      # 测指定端口（Electron 版端口是随机的）
    set FS_PORT=49045 & python tools\selftest.py   # 也可以用环境变量指定
"""

import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid

# 端口优先级：命令行参数 > 环境变量 FS_PORT > 默认 8765。
# 为什么要能改端口？因为 Electron 版每次启动都会随机分配一个空闲端口，
# 写死 8765 就只能测命令行版，测不了桌面窗口版。
_port = (sys.argv[1] if len(sys.argv) > 1 else os.environ.get("FS_PORT", "8765"))
BASE = "http://127.0.0.1:%s" % _port
PIN = None  # PIN 门禁：main() 里先取，请求统一带 x-pin 头
# 测试用的临时文件放在项目目录下的 .selftest-tmp，测完自动删除。
#
# 为什么不用系统临时目录（tempfile.gettempdir()）？
# 因为那个目录在 C 盘（C:\Users\你\AppData\Local\Temp），
# 会往系统盘留垃圾文件。改成项目内目录后：
#   1. 不污染 C 盘
#   2. 所有测试产物都在项目文件夹里，一眼能看到、随时能清
#   3. 脚本结束时会自动删掉自己建的文件和目录
_TMP_DIR = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), ".selftest-tmp"
)
os.makedirs(_TMP_DIR, exist_ok=True)
TMP = _TMP_DIR


def cleanup():
    """删掉本次测试产生的临时文件，别在项目里留垃圾。"""
    try:
        for name in os.listdir(TMP):
            target = os.path.join(TMP, name)
            if os.path.isfile(target):
                os.remove(target)
        os.rmdir(TMP)
    except OSError:
        # 清理失败不影响测试结论，顶多留个空目录，不必报错打断用户
        pass


def _multipart(paths):
    """手工拼出 multipart/form-data 的请求体。

    为什么要自己拼？因为标准库没有现成的表单上传函数，
    而为了一个自测脚本再装 requests 不划算。
    """
    boundary = uuid.uuid4().hex
    body = bytearray()
    for path in paths:
        name = os.path.basename(path)
        with open(path, "rb") as fh:
            data = fh.read()
        body += ("--%s\r\n" % boundary).encode()
        body += (
            'Content-Disposition: form-data; name="files"; filename="%s"\r\n' % name
        ).encode("utf-8")
        body += b"Content-Type: application/octet-stream\r\n\r\n"
        body += data
        body += b"\r\n"
    body += ("--%s--\r\n" % boundary).encode()
    return bytes(body), "multipart/form-data; boundary=%s" % boundary


def _multipart_form(fields, paths):
    """带任意表单字段 + 文件附件的 multipart（分块上传用）。

    fields : [(字段名, 字段值), ...]
    paths  : [(字段名, 文件路径), ...]
    """
    boundary = uuid.uuid4().hex
    body = bytearray()
    for name, value in fields:
        body += ("--%s\r\n" % boundary).encode()
        body += ('Content-Disposition: form-data; name="%s"\r\n\r\n' % name).encode()
        body += str(value).encode("utf-8")
        body += b"\r\n"
    for name, path in paths:
        fname = os.path.basename(path)
        with open(path, "rb") as fh:
            data = fh.read()
        body += ("--%s\r\n" % boundary).encode()
        body += (
            'Content-Disposition: form-data; name="%s"; filename="%s"\r\n' % (name, fname)
        ).encode("utf-8")
        body += b"Content-Type: application/octet-stream\r\n\r\n"
        body += data
        body += b"\r\n"
    body += ("--%s--\r\n" % boundary).encode()
    return bytes(body), "multipart/form-data; boundary=%s" % boundary


def post_form(url, fields, paths):
    """发一次带表单字段和文件的 POST。带 PIN 头。"""
    body, ctype = _multipart_form(fields, paths)
    hdrs = {"Content-Type": ctype}
    if PIN:
        hdrs["x-pin"] = PIN
    req = urllib.request.Request(
        url, data=body, headers=hdrs, method="POST"
    )
    with urllib.request.urlopen(req, timeout=60) as resp:
        return resp.status, resp.read()


def get(url, headers=None):
    """发一次 GET。PIN 门禁生效后所有数据接口都要 x-pin 头。

    注意 headers 返回的是 email.message.Message 对象，不要转成 dict！
    因为 HTTP 头名不区分大小写，Message.get() 也不区分，
    而 dict.get() 区分 —— 转成 dict 后用 "Content-Range" 就查不到
    实际是小写 "content-range" 的键，会误判成"服务器没返回该头"。
    """
    hdrs = dict(headers or {})
    if PIN:
        hdrs.setdefault("x-pin", PIN)
    req = urllib.request.Request(url, headers=hdrs)
    with urllib.request.urlopen(req, timeout=20) as resp:
        return resp.status, resp.read(), resp.headers


def post_upload(paths):
    body, ctype = _multipart(paths)
    return post_raw(BASE + "/api/upload", body, ctype)


def post_raw(url, body, ctype):
    """发一次任意 multipart POST，返回 (status, json)。带 PIN 头。"""
    hdrs = {"Content-Type": ctype}
    if PIN:
        hdrs["x-pin"] = PIN
    req = urllib.request.Request(
        url, data=body, headers=hdrs, method="POST"
    )
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        try:
            detail = json.loads(exc.read().decode("utf-8"))
        except Exception:
            detail = {"detail": "non-json"}
        return exc.code, detail


def main():
    global PIN
    ok = True

    # --- 0 PIN 门禁 ---
    # /api/pin 是开放接口（引导用），据此拿到 PIN；数据接口全部要 x-pin 头。
    try:
        with urllib.request.urlopen(BASE + "/api/pin", timeout=10) as resp:
            PIN = json.loads(resp.read().decode("utf-8"))["pin"]
        print(f"[0 PIN] 服务器 PIN = {PIN}")
        # 错误 PIN 必须被拒
        req = urllib.request.Request(BASE + "/api/files",
                                     headers={"x-pin": "000000"})
        try:
            urllib.request.urlopen(req, timeout=10)
            print("[0 PIN] 错误 PIN 竟然通过了 —— 门禁失效！")
            ok = False
        except urllib.error.HTTPError as exc:
            print(f"[0 PIN] 错误 PIN 被拒 HTTP {exc.code}（符合预期）")
            ok &= exc.code == 403
        # 无 PIN 头也必须被拒
        req = urllib.request.Request(BASE + "/api/files")
        try:
            urllib.request.urlopen(req, timeout=10)
            print("[0 PIN] 无 PIN 头竟然通过了 —— 门禁失效！")
            ok = False
        except urllib.error.HTTPError as exc:
            print(f"[0 PIN] 无 PIN 被拒 HTTP {exc.code}（符合预期）")
            ok &= exc.code == 403
    except Exception as exc:
        print(f"[0 PIN] 失败: {exc!r}")
        ok = False

    src = os.path.join(TMP, "fstest_confirm_%d.bin" % int(time.time()))
    payload = b"File Shell self test line\n" * 500
    with open(src, "wb") as fh:
        fh.write(payload)
    print("[准备] 生成测试文件 %d 字节" % len(payload))
    print()

    # --- 1 报备 + 单发上传 + 确认落盘 ---
    # confirm 机制：先报备（文件名/大小），上传进暂存区，确认后才落盘。
    confirm_name = os.path.basename(src)
    try:
        req = urllib.request.Request(
            BASE + "/api/upload/request",
            data=json.dumps({"files": [{"name": confirm_name, "size": len(payload)}]}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            request_id = json.loads(resp.read().decode("utf-8"))["request_id"]
        print(f"[1 报备] HTTP {resp.status}，request_id = {request_id[:12]}…")
    except Exception as exc:
        print(f"[1 报备] 失败: {exc!r}")
        ok = False
        request_id = None

    if request_id:
        body, ctype = _multipart_form(
            [("request", request_id)], [("files", src)]
        )
        try:
            status, data = post_raw(BASE + "/api/upload", body, ctype)
            print(f"[1 上传] HTTP {status} -> {json.dumps(data, ensure_ascii=False)[:150]}")
            if status != 200:
                ok = False
        except urllib.error.HTTPError as exc:
            print(f"[1 上传] 失败 HTTP {exc.code}: {exc.read()[:150]}")
            ok = False

        # 确认前：文件不应出现在 downloads 列表里
        try:
            _, body_list, _ = get(BASE + "/api/files")
            names = [f.get("name") for f in
                     json.loads(body_list.decode("utf-8")).get("files", [])
                     if isinstance(f, dict)]
            staged_only = not any(n and n == confirm_name for n in names)
            print(f"[1 未确认] downloads 里还没有该文件 = {staged_only}（暂存区隔离 = {staged_only}）")
            ok &= staged_only
        except Exception as exc:
            print(f"[1 未确认] 失败: {exc!r}")
            ok = False

        # 接收方确认 → 落盘
        try:
            conf = urllib.request.Request(
                BASE + "/api/upload/confirm",
                data=json.dumps({"request_id": request_id, "accept": True}).encode(),
                headers={"Content-Type": "application/json", "x-pin": PIN},
                method="POST",
            )
            with urllib.request.urlopen(conf, timeout=10) as resp:
                result = json.loads(resp.read().decode("utf-8"))
            print(f"[1 确认] HTTP {resp.status} -> 落盘 {result.get('landed')}")
            if not result.get("landed"):
                ok = False
        except Exception as exc:
            print(f"[1 确认] 失败: {exc!r}")
            ok = False

    # --- 2 列表 ---
    names = []
    try:
        status, body, _ = get(BASE + "/api/files")
        payload_list = json.loads(body.decode("utf-8"))
        # 接口返回 {"count": N, "files": [...]}，不是裸数组。
        if isinstance(payload_list, dict):
            files = payload_list.get("files", [])
        else:
            files = payload_list
        names = [f.get("name") for f in files if isinstance(f, dict)]
        print("[2 列表] HTTP %d，共 %d 个文件，前 5 个: %s"
              % (status, len(files), names[:5]))
    except Exception as exc:
        print("[2 列表] 失败: %r" % exc)
        ok = False

    saved = next((n for n in names if n and n == confirm_name), None)

    # --- 3 下载并逐字节校验 ---
    if saved:
        try:
            status, body, hdrs = get(BASE + "/download/" + urllib.parse.quote(saved))
            same = body == payload
            print("[3 下载] HTTP %d，收到 %d 字节，与原件逐字节一致=%s"
                  % (status, len(body), same))
            print("        Accept-Ranges: %s" % hdrs.get("Accept-Ranges"))
            if not same:
                ok = False
        except Exception as exc:
            print("[3 下载] 失败: %r" % exc)
            ok = False
    else:
        print("[3 下载] 跳过：列表里没找到刚上传的文件")
        ok = False

    # --- 4 断点续传（Range 请求）---
    if saved:
        try:
            status, body, hdrs = get(
                BASE + "/download/" + urllib.parse.quote(saved),
                headers={"Range": "bytes=0-9"},
            )
            cr = hdrs.get("Content-Range")
            print("[4 断点] HTTP %d，返回 %d 字节，Content-Range=%s"
                  % (status, len(body), cr))
            if status != 206 or not cr:
                print("        注意：期望 206 且带 Content-Range，说明未正确处理 Range")
                ok = False
        except urllib.error.HTTPError as exc:
            print("[4 断点] HTTP %d —— 服务器不接受 Range 请求" % exc.code)
            ok = False
        except Exception as exc:
            print("[4 断点] 失败: %r" % exc)
            ok = False

    # --- 5 路径穿越防护 ---
    try:
        status, body, _ = get(BASE + "/download/..%2f..%2fserver%2fmain.py")
        print("[5 防护] 危险路径竟然返回 HTTP %d，%d 字节 —— 防护失效！"
              % (status, len(body)))
        ok = False
    except urllib.error.HTTPError as exc:
        print("[5 防护] 危险路径被拒绝 HTTP %d（符合预期）" % exc.code)
    except Exception as exc:
        print("[5 防护] 异常: %r" % exc)

    # --- 6 静态资源：网页/样式/脚本必须都能加载 ---
    # 这三样任何一个 404，界面就会显示成一团没有样式、没有交互的裸 HTML。
    for name, path in (("页面", "/"), ("样式", "/static/app.css"),
                       ("脚本", "/static/app.js")):
        try:
            status, body, _ = get(BASE + path)
            good = status == 200 and len(body) > 100
            print("[6 %s] HTTP %d，%d 字节%s"
                  % (name, status, len(body), "" if good else "  ← 内容偏小，可疑"))
            if not good:
                ok = False
        except Exception as exc:
            print("[6 %s] 失败: %r" % (name, exc))
            ok = False

    # --- 7 分块上传 + 断点续传 + 确认门禁 ---
    # 模拟"传到一半断了"：报备 → 发前两个分片 → 查询状态 → 坏分片被拒 →
    # 未确认时 commit 应被拒（403）→ 确认 → commit 拼接 → 逐字节校验。
    big_src = os.path.join(TMP, "fstest_big.bin")
    big_payload = os.urandom(5 * 1024 * 1024 + 12345)   # 5MB 多一点，凑出 3 片
    with open(big_src, "wb") as fh:
        fh.write(big_payload)
    print()
    print("[准备] 大文件 %d 字节，分 3 片（2MB + 2MB + 余数）" % len(big_payload))

    import math
    chunk_size = 2 * 1024 * 1024
    total = math.ceil(len(big_payload) / chunk_size)
    session = uuid.uuid4().hex[:16]

    # 7-pre 报备（分块通道同样要先报备，commit 时服务端查确认状态）
    try:
        req = urllib.request.Request(
            BASE + "/api/upload/request",
            data=json.dumps({"files": [{"name": "fstest_big.bin", "size": len(big_payload)}]}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            big_request_id = json.loads(resp.read().decode("utf-8"))["request_id"]
        print(f"[7 报备] HTTP {resp.status}，request_id = {big_request_id[:12]}…")
    except Exception as exc:
        print(f"[7 报备] 失败: {exc!r}")
        big_request_id = None

    ok7 = big_request_id is not None

    # 7a 前两个分片（带 request 字段）
    for index in (0, 1):
        lo, hi = index * chunk_size, min((index + 1) * chunk_size, len(big_payload))
        part_path = os.path.join(TMP, "fstest_part.bin")
        with open(part_path, "wb") as fh:
            fh.write(big_payload[lo:hi])
        try:
            status, _ = post_form(
                BASE + "/api/upload/chunk",
                [("session", session), ("request", big_request_id),
                 ("filename", "fstest_big.bin"),
                 ("size", str(len(big_payload))), ("index", str(index)),
                 ("total", str(total))],
                [("chunk", part_path)],
            )
            print(f"[7a 分片{index}] HTTP {status}")
            if status != 200:
                ok7 = False
        except urllib.error.HTTPError as exc:
            print(f"[7a 分片{index}] 失败 HTTP {exc.code}: {exc.read()[:120]}")
            ok7 = False

    # 7b 查询状态：应显示已收到 0、1，不完整
    try:
        status, body, _ = get(BASE + "/api/upload/status?session=" + session)
        st = json.loads(body.decode("utf-8"))
        resumed = st["received"] == [0, 1] and st["complete"] is False
        print(f"[7b 状态] HTTP {status}，已收到 {st['received']}，完整 = {st['complete']}"
              f"（续传依据正确 = {resumed}）")
        if not resumed:
            ok7 = False
    except Exception as exc:
        print(f"[7b 状态] 失败: {exc!r}")
        ok7 = False

    # 7c 坏分片（大小不符）必须被拒
    bad_part = os.path.join(TMP, "fstest_bad.bin")
    with open(bad_part, "wb") as fh:
        fh.write(b"short")
    try:
        post_form(
            BASE + "/api/upload/chunk",
            [("session", session), ("request", big_request_id),
             ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("index", "2"),
             ("total", str(total))],
            [("chunk", bad_part)],
        )
        print("[7c 坏分片] 大小不符的分片竟然被接受了 —— 防护失效！")
        ok7 = False
    except urllib.error.HTTPError as exc:
        print(f"[7c 坏分片] 大小不符被拒 HTTP {exc.code}（符合预期）")
    except Exception as exc:
        print(f"[7c 坏分片] 异常: {exc!r}")
        ok7 = False

    # 7d 补最后一片
    lo, hi = 2 * chunk_size, len(big_payload)
    with open(part_path, "wb") as fh:
        fh.write(big_payload[lo:hi])
    try:
        status, _ = post_form(
            BASE + "/api/upload/chunk",
            [("session", session), ("request", big_request_id),
             ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("index", "2"),
             ("total", str(total))],
            [("chunk", part_path)],
        )
        print(f"[7d 末片] HTTP {status}")
        if status != 200:
            ok7 = False
    except Exception as exc:
        print(f"[7d 末片] 失败: {exc!r}")
        ok7 = False

    # 7e 未确认时 commit 必须被拒（confirm 门禁）
    try:
        status, resp = post_form(
            BASE + "/api/upload/commit",
            [("session", session), ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("total", str(total))],
            [],
        )
        print(f"[7e 门禁] 未确认竟然 commit 成功 HTTP {status} —— 防护失效！")
        ok7 = False
    except urllib.error.HTTPError as exc:
        gated = exc.code in (403, 409)
        print(f"[7e 门禁] 未确认 commit 被拒 HTTP {exc.code}（符合预期 = {gated}）")
        ok7 &= gated
    except Exception as exc:
        print(f"[7e 门禁] 异常: {exc!r}")
        ok7 = False

    # 7f 接收方确认 → commit 放行 → 逐字节校验
    try:
        conf = urllib.request.Request(
            BASE + "/api/upload/confirm",
            data=json.dumps({"request_id": big_request_id, "accept": True}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(conf, timeout=10) as resp:
            print(f"[7f 确认] HTTP {resp.status}")
        status, resp = post_form(
            BASE + "/api/upload/commit",
            [("session", session), ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("total", str(total))],
            [],
        )
        data = json.loads(resp.decode("utf-8"))
        print(f"[7f 拼接] HTTP {status} -> {json.dumps(data, ensure_ascii=False)[:120]}")
        if status != 200:
            ok7 = False
    except Exception as exc:
        print(f"[7f 拼接] 失败: {exc!r}")
        ok7 = False

    try:
        names = [f.get("name") for f in
                 json.loads(get(BASE + "/api/files")[1].decode("utf-8")).get("files", [])
                 if isinstance(f, dict)]
        saved = next((n for n in names if n and n.startswith("fstest_big")), None)
        if saved:
            status, body, _ = get(BASE + "/download/" + urllib.parse.quote(saved))
            same = body == big_payload
            print(f"[7g 校验] 下载 {saved}，{len(body)} 字节，与原件逐字节一致 = {same}")
            ok7 &= same
        else:
            print("[7g 校验] 列表里没找到 fstest_big.bin")
            ok7 = False
    except Exception as exc:
        print(f"[7g 校验] 失败: {exc!r}")
        ok7 = False

    # 会话目录应已被 commit 清掉
    leftovers = []
    uploads_dir = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                               ".uploads")
    if os.path.isdir(uploads_dir):
        leftovers = [d for d in os.listdir(uploads_dir) if d.startswith(session)]
    print(f"[7h 清理] .uploads 残留会话 = {leftovers or '无'}")
    ok7 &= not leftovers
    ok &= ok7

    # --- 8 无报备直接上传必须被拒 ---
    body8, ctype8 = _multipart_form(
        [], [("files", src)]
    )
    try:
        status, _ = post_raw(BASE + "/api/upload", body8, ctype8)
        gated = status == 400
        print(f"[8 无报备] 返回 HTTP {status}（被拒 = {gated}，符合预期）")
        ok &= gated
    except Exception as exc:
        print(f"[8 无报备] 异常: {exc!r}")
        ok = False

    # --- 9 拒绝流程：报备 → 上传 → 拒绝 → 不落盘、暂存清空 ---
    try:
        req = urllib.request.Request(
            BASE + "/api/upload/request",
            data=json.dumps({"files": [{"name": "fstest_reject.bin", "size": 4321}]}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            rid = json.loads(resp.read().decode("utf-8"))["request_id"]
        # 造一个 4321 字节的文件（先写文件再拼 body，顺序别反）
        with open(os.path.join(TMP, "fstest_reject_src.bin"), "wb") as fh:
            fh.write(b"R" * 4321)
        body9, ctype9 = _multipart_form(
            [("request", rid)], [("files", os.path.join(TMP, "fstest_reject_src.bin"))]
        )
        status9, _ = post_raw(BASE + "/api/upload", body9, ctype9)
        conf = urllib.request.Request(
            BASE + "/api/upload/confirm",
            data=json.dumps({"request_id": rid, "accept": False}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(conf, timeout=10) as resp:
            rejected = json.loads(resp.read().decode("utf-8")).get("rejected")
        names = [f.get("name") for f in
                 json.loads(get(BASE + "/api/files")[1].decode("utf-8")).get("files", [])
                 if isinstance(f, dict)]
        discarded = not any(n and n.startswith("fstest_reject") for n in names)
        print(f"[9 拒绝] 上传 HTTP {status9}，拒签结果 = {rejected}，"
              f"downloads 里没有该文件 = {discarded}")
        ok &= status9 == 200 and rejected and discarded
    except Exception as exc:
        print(f"[9 拒绝] 失败: {exc!r}")
        ok = False

    # --- 10 SHA-256 校验：坏哈希拒收、好哈希放行 ---
    try:
        import hashlib
        good_hash = hashlib.sha256(payload).hexdigest()
        bad_hash = "0" * 64
        # FormData 的文件名必须与清单名一致（服务端按它找暂存文件）
        for tag, use_hash in (("fstest_hash.bin", bad_hash),
                              ("fstest_hash_ok.bin", good_hash)):
            src10 = os.path.join(TMP, tag)
            with open(src10, "wb") as fh:
                fh.write(payload)
            req = urllib.request.Request(
                BASE + "/api/upload/request",
                data=json.dumps({"files": [{"name": tag, "size": len(payload), "sha256": use_hash}]}).encode(),
                headers={"Content-Type": "application/json", "x-pin": PIN},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                rid = json.loads(resp.read().decode("utf-8"))["request_id"]
            body10, ctype10 = _multipart_form(
                [("request", rid)], [("files", src10)]
            )
            status10, _ = post_raw(BASE + "/api/upload", body10, ctype10)
            conf = urllib.request.Request(
                BASE + "/api/upload/confirm",
                data=json.dumps({"request_id": rid, "accept": True}).encode(),
                headers={"Content-Type": "application/json", "x-pin": PIN},
                method="POST",
            )
            with urllib.request.urlopen(conf, timeout=10) as resp:
                result10 = json.loads(resp.read().decode("utf-8"))
            names = [f.get("name") for f in
                     json.loads(get(BASE + "/api/files")[1].decode("utf-8")).get("files", [])
                     if isinstance(f, dict)]
            if use_hash == bad_hash:
                # 坏哈希：corrupted 列表有它，且没落盘
                bad_discarded = tag not in names
                print(f"[10 哈希] 坏哈希报备上传 HTTP {status10}，"
                      f"坏文件未落盘 = {bad_discarded}")
                ok &= status10 == 200 and bad_discarded
            else:
                good_landed = tag in names
                print(f"[10 哈希] 好哈希报备上传 HTTP {status10}，落盘 = {good_landed}")
                ok &= status10 == 200 and good_landed
    except Exception as exc:
        print(f"[10 哈希] 失败: {exc!r}")
        ok = False

    # --- 11 剪贴板文本互传 ---
    try:
        send = urllib.request.Request(
            BASE + "/api/clipboard/send",
            data=json.dumps({"text": "hello from selftest"}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(send, timeout=10) as resp:
            status11 = resp.status
        _, body11, _ = get(BASE + "/api/clipboard")
        data11 = json.loads(body11.decode("utf-8"))
        same = data11.get("text") == "hello from selftest" and data11.get("mtime", 0) > 0
        print(f"[11 剪贴板] 发送 HTTP {status11}，收到回读 = {data11.get('text')!r}，"
              f"mtime > 0 = {data11.get('mtime', 0) > 0}")
        ok &= status11 == 200 and same
    except Exception as exc:
        print(f"[11 剪贴板] 失败: {exc!r}")
        ok = False

    # --- 12 文件夹结构落地：manifest 带 path → 子目录 ---
    try:
        folder_src = os.path.join(TMP, "fstest_folder_src.bin")
        with open(folder_src, "wb") as fh:
            fh.write(b"folder-content")
        req = urllib.request.Request(
            BASE + "/api/upload/request",
            data=json.dumps({"files": [
                {"name": "fstest_folder_src.bin", "size": 13,
                 "path": "vacation/fstest_folder_src.bin"}]}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=10) as resp:
            rid = json.loads(resp.read().decode("utf-8"))["request_id"]
        body12, ctype12 = _multipart_form(
            [("request", rid)], [("files", folder_src)]
        )
        status12, _ = post_raw(BASE + "/api/upload", body12, ctype12)
        conf = urllib.request.Request(
            BASE + "/api/upload/confirm",
            data=json.dumps({"request_id": rid, "accept": True}).encode(),
            headers={"Content-Type": "application/json", "x-pin": PIN},
            method="POST",
        )
        with urllib.request.urlopen(conf, timeout=10) as resp:
            result12 = json.loads(resp.read().decode("utf-8"))
        # 文件应落在 downloads/vacation/ 下
        landed = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                              "downloads", "vacation", "fstest_folder_src.bin")
        structured = os.path.isfile(landed)
        # 平铺目录里不应有它
        flat = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                            "downloads", "fstest_folder_src.bin")
        not_flat = not os.path.isfile(flat)
        print(f"[12 文件夹] 上传 HTTP {status12}，结构化落地 downloads/vacation/ = {structured}，"
              f"平铺目录无该文件 = {not_flat}")
        ok &= status12 == 200 and structured and not_flat
    except Exception as exc:
        print(f"[12 文件夹] 失败: {exc!r}")
        ok = False

    print()
    print("=" * 44)
    print("自测结论：" + ("全部通过" if ok else "存在问题，见上文标记"))
    print("=" * 44)
    return 0 if ok else 1


if __name__ == "__main__":
    try:
        # 不管测试成功还是中途报错，都要把临时文件清掉
        raise SystemExit(main())
    finally:
        cleanup()
