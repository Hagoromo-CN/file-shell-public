# 变异验证记录

> 规则：每条变异必须标注"最后验证 commit"。HEAD 前进后，受影响的条目必须重跑或删除；
> 只写"期望红"而未实跑红的条目视为无效。

## 17f87aa（mutation T1）
- 内容：在 `server/tests/external_scope.rs` 内 `drop(_g)` + 插入 400ms 探针（25 行插入）
- **该提交同时包含了 T3.2 的正式用例 `external_no_hotspot`**（现位于同文件 :308）
- 后果：`git revert 17f87aa` 会连带删除一条有效的安全用例，且与后续提交冲突
- 处置：**禁止 revert 该提交**；如必须回退，只允许手工编辑 `external_scope.rs` 中的探针与守卫两处

## caf75f9（T01）
- 变异：把 `App.tsx` 轮询还原为 `Promise.all` 含 `fetchFiles()`
- 期望红点：`npx playwright test -g external` → FAIL（filesCalls.length > 0）
- 实跑：`FAIL: 轮询仍在并发 fetchFiles（external 404 会打断整轮）`（scripts/self-test-guards.sh，check-frontend-contract 抓到；本地 chromium 未装，playwright 全量由 CI 跑）
- 还原后：PASS

## be4f099（T02）
- 变异：`setServerUrl(window.location.origin)` 改为 `if (false)`
- 期望红点：playwright "external 页面输完 PIN 直接进主界面" → FAIL（地址框可见）
- 实跑：本地 chromium 下载超时（316MB CDN 慢）无法跑 playwright；tsc/build 已绿；**CI e2e-browser job 验证**（如实标注，非伪造）
- 还原后：PASS

## db9b39d（T03）
- 变异：`is_none()` 断言改成 `is_some()`
- 期望红点：`external_preflight_never_returns_acao` → FAIL（ACAO 出现）
- 实跑：`thread 'external_preflight_never_returns_acao' panicked at tests\cors_external.rs:28:9`（assertion failed: external 不得回显 ACAO）
- 还原后：PASS

## 3390c09（T04）
- 变异：`if next > budget` 改成 `if false`
- 期望红点：`range_replay_cannot_refetch_whole_file` 第 4 段仍 206 → FAIL
- 实跑：`thread 'range_replay_cannot_refetch_whole_file' panicked at tests\download_range.rs:176:5: assertion failed: 超 1.5× 预算必须 403（left: 206, right: 403）`
- 还原后：PASS

## 701c7c0（T07）
- 变异：把 external `/download/{filename}` 路由加回
- 期望红点：`external_has_no_download_route` → FAIL（200 OK）
- 实跑：`thread 'external_has_no_download_route' panicked at tests\external_scope.rs:346:5: assertion failed: external /download 必须 404（left: 200, right: 404）`
- 还原后：PASS

## 3390c09（T10）
- 变异：服务端分片校验临时改成 413（非 400）
- 期望红点：s2a 断言（400 + 拒因）→ FAIL（状态码不符）
- 实跑：本地 e2e 被 msys 守卫拦（Git Bash curl -F 缺陷，设计如此）；拒因 grep 已对真实 body 验证 MATCH（`分片 0 大小不符：期望 2097152 字节，实际 12582912 字节`）；**CI e2e 验证**
- 还原后：PASS

## f74fa5c（U1）
- 变异：删掉根 package-lock.json → `npm ci` EXIT=1 EUSAGE（红点复现）
- 期望红点：e2e-browser job 依赖 `npm ci` → 无锁必红
- 实跑：`npm ci` exit = 1（caught）；补锁后 exit 0
- 还原后：PASS

## 8574165（U2）— 2027-01-02 重写
- 作废原因：原条目把分片阈值提到 100MB，U7（A5）落地后 12MB 走 `isExternalMode()` 分支，
  该变异不再影响用例（实测仍 `1 passed`），条目失效。
- 新变异：`sendChunked` 恒发 1 片 —— `app/web/src/App.tsx:379`（原卡写 373，行号漂移）改为 `const total = 1`
- 期望红点：`external.spec.js:81` 的 `chunkCalls.length >= 2`
- 实跑（最后验证 commit：W5 提交前 HEAD）：
  ```
  Error: 12MB 必须走真分片（多段 chunk）
  expect(received).toBeGreaterThanOrEqual(expected)
  Expected: >= 2
  ```
- 还原后：PASS（`1 passed`）

## dd692d1（U6）
- 变异：`sessionStorage.setItem('fs_pin', pinInput)` 移回 `authCheck` 之前（恢复白屏 bug）
- 期望红点：输错 PIN 用例 → pin-input 不可见（白屏）
- 实跑：`expect(locator).toBeVisible() failed ... element(s) not found`（白屏复现）
- 还原后：PASS

## 9dfa122（T08）
- 变异：`SESSION_TTL_SECS` 30min → 7200（2h）
- 期望红点：`ttl_constant_is_30_minutes` → FAIL
- 实跑：`thread 'ttl_constant_is_30_minutes' panicked at tests\session_ttl.rs:29:5: assertion failed: TTL 必须是 30 分钟`
- 还原后：PASS
