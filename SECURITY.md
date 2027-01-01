# Security Policy

## 签名密钥轮换通告（2027-01）

**日期**：2027-01-01
**原因**：旧 keystore（`fileshell.keystore`）曾入库（commit `ea3436a`），视为已泄漏。
**影响**：老用户必须卸载旧版后安装新版（签名变更导致无法覆盖安装）。
**新指纹**：由 `keytool -list -v -keystore .apk-sign/fileshell-2027.keystore` 生成（指纹不入库）。

旧 keystore 已于 2027-01 作废。新 keystore（`fileshell-2027.keystore`）仅由 CI secret / 本地环境变量注入，不再入库。

### 历史清理命令（由仓库所有者执行，本仓库不自动执行）

```bash
git filter-repo --path .apk-sign --path .verify-apk.apk --invert-paths
# 后果：所有 commit hash 变更；所有 fork 失效；需 force push；协作者需重新 clone
```

## 安全边界

```
local  router (0.0.0.0:8765)：/api/info, /api/pin, /api/hotspot, /api/auth/check, /api/files,
  /api/upload*, /api/dir*, /api/clipboard*, /api/logs, /api/pin/set, /api/download-token, /download/*
external router (0.0.0.0:8766)：/api/info(脱敏), /api/auth/check, /api/upload/request,
  /api/upload/chunk, /api/upload/status, /api/upload/commit   （/download/* 仅 local 端口；外部只做发送）
外部页面只做发送：不提供文件列表、不提供 download-token、不提供剪贴板。
明文 HTTP：局域网内可被同网段嗅探，PIN 仅为防误连与防随手访问，不是传输加密。
```

- **PIN 门禁**：数据端点需 `x-pin` 头；`/api/pin` 仅回环对端可读（局域网对端 403，跨源 403）；`/api/auth/check` 是 PIN 校验专用端点（两个 router 都挂）
- **CORS**：本机路由仅回显回环 Origin（`127.0.0.1`/`localhost`，端口不限）；external 不返回 `Access-Control-Allow-Origin`
- **下载 token**：5 分钟有效、绑定文件名。整文件 GET 一次性消费；Range 续传共享 file_size×1.5（1.5×）字节预算，超预算或过期即 403

## 传输安全

传输为**明文 HTTP**，PIN 与文件内容可被同网段嗅探；仅在可信局域网使用。
