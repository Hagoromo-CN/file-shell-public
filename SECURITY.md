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

- **路由切分**：localhost HTTP（端口 8765）暴露全部接口；external HTTP（端口 8766）仅暴露发送侧接口（`/api/info`、`/api/upload/request`、`/api/upload/chunk`、`/api/upload/status`、`/api/upload/commit`、`/download/*`）
- **PIN 门禁**：数据端点需 `x-pin` 头；`/api/pin` 仅同源可读，跨源一律 403
- **CORS**：本机路由仅回显 `127.0.0.1`/`localhost` Origin；external 不返回 `Access-Control-Allow-Origin`
- **下载 token**：5 分钟有效、绑定文件名、一次性消费

## 传输安全

传输为**明文 HTTP**，PIN 与文件内容可被同网段嗅探；仅在可信局域网使用。
