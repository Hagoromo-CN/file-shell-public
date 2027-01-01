# Changelog

## 0.22.0

### 行为变更

- **分片上传落地时机（R1）**：分片上传不再由发送端 commit；发送方传完分片即结束，接收方点"接收"后由服务端拼接落地。消除 commit 403 时序死锁。
- **会话配额与清理（R2）**：`_pending` 目录不计入会话配额；失败会话在拒绝时释放；会话 TTL 从 24h 收紧到 2h。429 文案含当前会话数与自动清理提示。
- **测试串行化（R3）**：`env_setup()` 交出 guard，锁活到测试体结束；`cargo test` 在默认线程数与 `--test-threads=8` 下均 100% 稳定。
- **外部页面可用性（T01–T03）**：external 页面轮询不再被 `/api/files` 404 打断（404 兜底 + 按 mode 取数）；同源直开自动设地址，不再手抄；Tauri 接收端改为"仅浏览器同源"提示。跨源接收不支持（浏览器预检限制）。
- **external 删除下载端点（T07）**：`/download/*` 仅 local 端口；外部只做发送。
- **下载 token 字节预算（T04）**：整文件 GET 一次性消费；Range 续传共享 file_size×1.5 字节预算，超预算即 403。
- **会话 TTL 30 分钟（T08）**：`sweep_sessions_at` 纯函数可注入时间；4 次中断上传最多堵 30 分钟。
- **依赖升级**：serde_json 1.0.157（关闭 4 条 RUSTSEC 通告）/ sha2 0.11.3 / getrandom 0.4（API `fill()`）/ tokio 1.55.1 / tauri 2.13.1。
- **CI 加固**：`--locked` 锁一致性门禁（server + tauri）；全脚本语法门禁；Playwright 浏览器 e2e job；守卫自检（self-test-guards）。

### 历史 tag 偏移（v12.9 实测）

45 个历史 tag 全部打在版本 bump 之前（tag 名比该 commit 版本大一版，抽检：
v0.21.0→0.20.1 / v0.20.1→0.20.0 / v0.20.0→0.19.0 / v0.19.0→0.18.0）。`check-tag-version.sh` 只约束脚本引入之后的 tag；历史漂移不再修复（不改写历史）。
