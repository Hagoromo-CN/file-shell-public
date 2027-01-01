# 变异验证记录

## 17f87aa（mutation T1）
- 内容：在 `server/tests/external_scope.rs` 内 `drop(_g)` + 插入 400ms 探针（25 行插入）
- **该提交同时包含了 T3.2 的正式用例 `external_no_hotspot`**（现位于同文件 :308）
- 后果：`git revert 17f87aa` 会连带删除一条有效的安全用例，且与后续提交冲突
- 处置：**禁止 revert 该提交**；如必须回退，只允许手工编辑 `external_scope.rs` 中的探针与守卫两处
