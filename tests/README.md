# Server Tests

## 运行

```bash
cd server && cargo test
cargo test -- --test-threads=8   # high concurrency (proves no serial masking)
```

## 测试名 ↔ 报告条目映射（C16：名字描述性，编号会漂移，只改这张表）

| 测试名 | 报告条目 | 锁定行为 |
|---|---|---|
| `blocker_local_port_reachable` | v3 1.1 | 本机 HTTP 端口可达（external 不回退） |
| `blocker_1_2_pin_set_dir_no_gate` | v3 1.2 | /api/pin/set、/api/dir 需 PIN |
| `blocker_1_4_pin_predictable` | v3 1.4 | PIN 6 位数字格式 |
| `blocker_2_1_confirm_staged_name_mismatch` | v3 2.1 | confirm 用 safe_name 匹配暂存名 |
| `blocker_download_traversal_rejected` | v3 2.3 | /download 路径穿越被拒 |
| `blocker_2_4_chunk_no_gate` | v3 2.4 | 分片必须带 request（报备） |
| `blocker_dir_outside_allow_root_rejected` | v3 2.5 | 目录改在 allow_root 外被拒 |
| `blocker_files_list_no_escape` | v3 2.6 | /api/files 只列下载目录内文件 |
| `blocker_2_9_upload_full_memory` | v3 2.9 | 流式上传不整读内存 |
| `staging_dir_is_swept_after_ttl` | v5 S8 | staging 在 runtime/ 且 TTL 清理 |
| `legacy_staging_in_downloads_is_cleaned` | v5 S8 | 旧版 .staging-* 残骸清理 |

## 台账

`tests/expected_failures.txt` 由 `scripts/gen-ledger.sh` 生成（CI 漂移检查：删一行就红）。
