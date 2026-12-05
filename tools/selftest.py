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
import urllib.error
import urllib.parse
import urllib.request
import uuid

# 端口优先级：命令行参数 > 环境变量 FS_PORT > 默认 8765。
# 为什么要能改端口？因为 Electron 版每次启动都会随机分配一个空闲端口，
# 写死 8765 就只能测命令行版，测不了桌面窗口版。
_port = (sys.argv[1] if len(sys.argv) > 1 else os.environ.get("FS_PORT", "8765"))
BASE = "http://127.0.0.1:%s" % _port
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
    """发一次带表单字段和文件的 POST。"""
    body, ctype = _multipart_form(fields, paths)
    req = urllib.request.Request(
        url, data=body, headers={"Content-Type": ctype}, method="POST"
    )
    with urllib.request.urlopen(req, timeout=60) as resp:
        return resp.status, resp.read()


def get(url, headers=None):
    """发一次 GET。

    注意 headers 返回的是 email.message.Message 对象，不要转成 dict！
    因为 HTTP 头名不区分大小写，Message.get() 也不区分，
    而 dict.get() 区分 —— 转成 dict 后用 "Content-Range" 就查不到
    实际是小写 "content-range" 的键，会误判成"服务器没返回该头"。
    """
    req = urllib.request.Request(url, headers=headers or {})
    with urllib.request.urlopen(req, timeout=20) as resp:
        return resp.status, resp.read(), resp.headers


def post_upload(paths):
    body, ctype = _multipart(paths)
    req = urllib.request.Request(
        BASE + "/api/upload",
        data=body,
        headers={"Content-Type": ctype},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=60) as resp:
        return resp.status, json.loads(resp.read().decode("utf-8"))


def main():
    ok = True

    src = os.path.join(TMP, "fstest_upload.bin")
    payload = b"File Shell self test line\n" * 500
    with open(src, "wb") as fh:
        fh.write(payload)
    print("[准备] 生成测试文件 %d 字节" % len(payload))
    print()

    # --- 1 上传 ---
    try:
        status, data = post_upload([src])
        print("[1 上传] HTTP %d -> %s"
              % (status, json.dumps(data, ensure_ascii=False)[:300]))
        if status != 200:
            ok = False
    except urllib.error.HTTPError as exc:
        print("[1 上传] 失败 HTTP %d: %s" % (exc.code, exc.read()[:200]))
        ok = False
    except Exception as exc:
        print("[1 上传] 失败: %r" % exc)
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

    saved = next((n for n in names if n and n.startswith("fstest_upload")), None)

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

    # --- 7 分块上传 + 断点续传 ---
    # 模拟"传到一半断了"：先发前两个分片，查询状态，再补最后一片，拼接。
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
    ok7 = True

    # 7a 前两个分片
    for index in (0, 1):
        lo, hi = index * chunk_size, min((index + 1) * chunk_size, len(big_payload))
        part_path = os.path.join(TMP, "fstest_part.bin")
        with open(part_path, "wb") as fh:
            fh.write(big_payload[lo:hi])
        try:
            status, _ = post_form(
                BASE + "/api/upload/chunk",
                [("session", session), ("filename", "fstest_big.bin"),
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
            [("session", session), ("filename", "fstest_big.bin"),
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

    # 7d 补最后一片 + 拼接
    lo, hi = 2 * chunk_size, len(big_payload)
    with open(part_path, "wb") as fh:
        fh.write(big_payload[lo:hi])
    try:
        status, _ = post_form(
            BASE + "/api/upload/chunk",
            [("session", session), ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("index", "2"),
             ("total", str(total))],
            [("chunk", part_path)],
        )
        print(f"[7d 末片] HTTP {status}")
        if status != 200:
            ok7 = False
        status, resp = post_form(
            BASE + "/api/upload/commit",
            [("session", session), ("filename", "fstest_big.bin"),
             ("size", str(len(big_payload))), ("total", str(total))],
            [],
        )
        data = json.loads(resp.decode("utf-8"))
        print(f"[7d 拼接] HTTP {status} -> {json.dumps(data, ensure_ascii=False)[:120]}")
        if status != 200:
            ok7 = False
    except Exception as exc:
        print(f"[7d 拼接] 失败: {exc!r}")
        ok7 = False

    # 7e 拼接结果逐字节校验 + 会话目录已清理
    try:
        names = [f.get("name") for f in
                 json.loads(get(BASE + "/api/files")[1].decode("utf-8")).get("files", [])
                 if isinstance(f, dict)]
        saved = next((n for n in names if n and n.startswith("fstest_big")), None)
        if saved:
            status, body, _ = get(BASE + "/download/" + urllib.parse.quote(saved))
            same = body == big_payload
            print(f"[7e 校验] 下载 {saved}，{len(body)} 字节，与原件逐字节一致 = {same}")
            ok7 &= same
        else:
            print("[7e 校验] 列表里没找到 fstest_big.bin")
            ok7 = False
    except Exception as exc:
        print(f"[7e 校验] 失败: {exc!r}")
        ok7 = False

    # 会话目录应已被 commit 清掉
    leftovers = []
    uploads_dir = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))),
                               ".uploads")
    if os.path.isdir(uploads_dir):
        leftovers = [d for d in os.listdir(uploads_dir) if d.startswith(session)]
    print(f"[7f 清理] .uploads 残留会话 = {leftovers or '无'}")
    ok7 &= not leftovers
    ok &= ok7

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
