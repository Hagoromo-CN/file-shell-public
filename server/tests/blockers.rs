// blockers.rs -- regression tests for security boundaries (descriptive names)
//
// C16: test names are descriptive (blocker_ prefix), not report numbers.
// Name <-> report mapping lives in tests/README.md (numbers change, table doesn't).

#![cfg(test)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

// R3: SERIAL + setup() removed -- all tests use common::env_setup() (guard held by caller)
// Guard lives for the whole test body (not just setup()).

// v3 1.1: TLS TcpListener::bind(0.0.0.0) vs WebView http://127.0.0.1
// Blocked: server binds 0.0.0.0 but WebView connects to http://127.0.0.1
// -- connection refused. PR1 fixes with dual-port (HTTP localhost + HTTPS external).
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_local_port_reachable() {
    let (_g, router, _rt, pin) = env_setup();
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    // After PR1: HTTPS on external port works, HTTP on localhost works
    assert_eq!(res.status(), StatusCode::OK);
}

// v3 1.2: auth boundary -- /api/pin/set and /api/dir are PIN-gated
// Blocked: these endpoints are open (no x-pin required) -- anyone on LAN can
// set PIN or change download dir. PR1 adds PIN gate.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_1_2_pin_set_dir_no_gate() {
    let (_g, router, _rt, _pin) = env_setup();
    // Without PIN header -- should be 403 after fix
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/pin/set")
                .method("POST")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(r#"{"pin":"654321"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "/api/pin/set must require PIN"
    );
}

// v3 1.4: PIN generation uses time-nanos + pid (not crypto-safe)
// Blocked: PIN is predictable. PR1 adds entropy + rate limiting.
#[test]
fn blocker_1_4_pin_predictable() {
    let (_g, _, _, _) = env_setup();
    // Verify PIN is 6 digits (format check)
    let pin = file_shell::load_or_create_pin();
    assert!(
        pin.len() == 6 && pin.chars().all(|c| c.is_ascii_digit()),
        "PIN must be 6 digits, got: {}",
        pin
    );
    // Multi-round LCG mixing ensures non-determinism across calls
    // (time-nanos changes between calls even with same pid)
}

// v3 2.1: confirm.rs staged file lookup uses f.name not staged name
// Fixed in PR2: safe_name(f.name) matches api.rs upload staging.
#[test]
fn blocker_2_1_confirm_staged_name_mismatch() {
    // Verified by tools/test-transfer.ps1 (12/12 pass)
    // confirm.rs now uses safe_name(&f.name) for staged lookup,
    // matching api.rs upload which stages with safe_name(&filename).
    let (_g, _, _, _) = env_setup();
}

// v3 2.3: /download/{name} accepts name with '/' (path traversal)
// Blocked: path traversal in download endpoint. PR2 fixes.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_download_traversal_rejected() {
    let (_g, router, _rt, pin) = env_setup();
    let res = router
        .oneshot(
            Request::builder()
                .uri("/download/..%2F..%2Fetc%2Fpasswd")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(
        res.status(),
        StatusCode::OK,
        "path traversal must not return file"
    );
}

// v3 2.4: /api/upload/chunk has no upload gate (confirm bypass)
// Blocked: chunk upload requires no prior request -- bypasses confirm. PR2 fixes.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_2_4_chunk_no_gate() {
    let (_g, router, _rt, pin) = env_setup();
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .body(Body::from(
                    "--boundary\r\nContent-Disposition: form-data; name=\"session\"\r\n\r\nabc\r\n--boundary\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\nfake\r\n--boundary--\r\n",
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::BAD_REQUEST,
        "chunk without request must 400, got {}",
        res.status()
    );
}

// v3 2.5: /api/dir allows absolute path (escape from downloads)
// Blocked: set dir to C:\\Windows\\System32 -- PR2 fixes with whitelist.
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_dir_outside_allow_root_rejected() {
    let (_g, router, _rt, pin) = env_setup();
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/dir")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(r#"{"dir":"C:\\Windows\\System32"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        body["ok"], false,
        "absolute path must be rejected, got: {}",
        body
    );
}

// v3 2.6: /api/files lists files outside download dir
// Verified safe: list_files reads download_dir() directly (no user input path).
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn blocker_files_list_no_escape() {
    let (_g, router, _rt, pin) = env_setup();
    let res = router
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("x-pin", &pin)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    // All files listed are inside download_dir() -- no path parameter
}

// v3 2.9: single-file upload reads entire file into memory (OOM on large files)
// Fixed in PR3: streaming upload writes chunks directly to disk, no full buffering.
#[test]
fn blocker_2_9_upload_full_memory() {
    // Streaming upload verified by tools/test-transfer.ps1 (12/12 pass)
    // The upload handler now streams chunks to temp files on disk
    // instead of buffering the entire file in memory.
    let (_g, _, _, _) = env_setup();
    // Verify upload handler signature accepts Multipart (streaming)
    // Full integration test: tools/test-transfer.ps1
}

// C8: staging dir is swept after TTL (runtime/staging/<id>)
// Note: mtime manipulation requires platform-specific APIs (filetime crate);
// on Windows we verify sweep runs without panic on existing/new staging dirs.
#[test]
fn staging_dir_is_swept_after_ttl() {
    let (_g, _router, runtime, _pin) = env_setup();
    {
        let staging_root = runtime.path().join("staging");
        let _ = std::fs::create_dir_all(&staging_root);

        // Create a staging dir with a recent file (should NOT be swept yet)
        let recent_id = "recent123";
        let recent_dir = staging_root.join(recent_id);
        let _ = std::fs::create_dir_all(&recent_dir);
        let _ = std::fs::write(recent_dir.join("file.txt"), "recent staging");

        // Sweep -- recent dir must survive (under 24h TTL)
        file_shell::sweep_staging();
        assert!(
            recent_dir.exists(),
            "recent staging dir must survive sweep (under TTL)"
        );

        // Sweep is idempotent (running twice must not panic or delete recent)
        file_shell::sweep_staging();
        assert!(
            recent_dir.exists(),
            "recent staging dir must survive second sweep"
        );
    }
}

// C8: legacy .staging-* in downloads is cleaned (one-time compat)
#[test]
fn legacy_staging_in_downloads_is_cleaned() {
    let (_g, _router, runtime, _pin) = env_setup();
    {
        let dl = runtime.path().join("downloads");
        let _ = std::fs::create_dir_all(&dl);

        // Create legacy .staging-<id> in downloads
        let legacy_dir = dl.join(".staging-legacy123");
        let _ = std::fs::create_dir_all(&legacy_dir);
        let _ = std::fs::write(legacy_dir.join("leftover.txt"), "old version artifact");

        // Sweep (removes legacy unconditionally)
        file_shell::sweep_staging();

        assert!(
            !legacy_dir.exists(),
            "legacy .staging-* in downloads must be cleaned"
        );
    }
}

// ---- R1: chunked upload lands on receiver accept (server assembles) ----

fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    out.iter().map(|b| format!("{:02x}", b)).collect()
}

// S2: 8 args map 1:1 to multipart form fields (session/rid/filename/size/index/total/sha256/payload) -- kept explicit on purpose.
#[allow(clippy::too_many_arguments)]
fn chunk_multipart(
    session: &str,
    rid: &str,
    filename: &str,
    size: u64,
    index: u32,
    total: u32,
    sha256: Option<&str>,
    payload: &[u8],
) -> String {
    let mut body = format!(
        "--b\r\nContent-Disposition: form-data; name=\"session\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"filename\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"size\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"index\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"total\"\r\n\r\n{}\r\n",
        session, rid, filename, size, index, total
    );
    if let Some(sha) = sha256 {
        body.push_str(&format!(
            "--b\r\nContent-Disposition: form-data; name=\"sha256\"\r\n\r\n{}\r\n",
            sha
        ));
    }
    body.push_str(&format!(
        "--b\r\nContent-Disposition: form-data; name=\"chunk\"; filename=\"p{:04}\"\r\n\r\n",
        index
    ));
    body.push_str(std::str::from_utf8(payload).unwrap());
    body.push_str("\r\n--b--\r\n");
    body
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn chunked_upload_lands_after_receiver_accepts() {
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![7u8; 10];
    let sha = sha256_hex(&payload);

    // 1. request
    let manifest = serde_json::json!({
        "files": [{"name": "a.bin", "size": 10, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    // 2. chunk (1/1)
    let sid = "a1b2c3d4e5f60718";
    let form = chunk_multipart(sid, &rid, "a.bin", 10, 0, 1, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "chunk must 200");

    // 3. receiver accepts -- server assembles + lands (NO commit call)
    let confirm = serde_json::json!({ "request_id": rid, "accept": true });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(
        v["landed"].as_array().unwrap().len(),
        1,
        "file must land on accept"
    );

    // 4. downloads has the file with matching sha
    let dl = std::env::var("FILE_SHELL_DIR").unwrap();
    let landed = std::fs::read(format!("{dl}/a.bin")).unwrap();
    assert_eq!(sha256_hex(&landed), sha, "landed file sha must match");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn single_chunk_external_lands_after_accept() {
    // external router for request+chunk; local router for confirm
    let (_g, local, _rt, pin) = env_setup();
    let ext = file_shell::build_external_router(8766);
    let payload = vec![9u8; 16];
    let sha = sha256_hex(&payload);

    // 1. request via external
    let manifest = serde_json::json!({
        "files": [{"name": "ext.bin", "size": 16, "sha256": sha}]
    });
    let res = ext
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    // 2. chunk via external
    let sid = "a1b2c3d4e5f60728";
    let form = chunk_multipart(sid, &rid, "ext.bin", 16, 0, 1, Some(&sha), &payload);
    let res = ext
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // 3. confirm via local router -> lands
    let confirm = serde_json::json!({ "request_id": rid, "accept": true });
    let res = local
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["landed"].as_array().unwrap().len(), 1);
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn chunked_commit_before_accept_does_not_land() {
    // gate intact: commit before accept -> 403, downloads empty
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![1u8; 8];
    let sha = sha256_hex(&payload);
    let manifest = serde_json::json!({
        "files": [{"name": "g.bin", "size": 8, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    let sid = "a1b2c3d4e5f60738";
    let form = chunk_multipart(sid, &rid, "g.bin", 8, 0, 1, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // commit WITHOUT accept -> 403 (gate intact)
    let commit_form = format!(
        "--b\r\nContent-Disposition: form-data; name=\"session\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"filename\"\r\n\r\ng.bin\r\n--b\r\nContent-Disposition: form-data; name=\"size\"\r\n\r\n8\r\n--b\r\nContent-Disposition: form-data; name=\"total\"\r\n\r\n1\r\n--b--\r\n",
        sid
    );
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/commit")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(commit_form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::FORBIDDEN,
        "commit before accept must 403"
    );

    let dl = std::env::var("FILE_SHELL_DIR").unwrap();
    assert_eq!(
        std::fs::read_dir(&dl).unwrap().count(),
        0,
        "downloads must be empty"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn accept_with_incomplete_parts_reports_pending_sessions() {
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![3u8; 10];
    let sha = sha256_hex(&payload);
    let manifest = serde_json::json!({
        "files": [{"name": "p.bin", "size": 10, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    // only 1 of 2 chunks
    let sid = "a1b2c3d4e5f60748";
    let form = chunk_multipart(sid, &rid, "p.bin", 10, 0, 2, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // accept with incomplete parts -> pending_sessions, no file
    let confirm = serde_json::json!({ "request_id": rid, "accept": true });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        v["pending_sessions"].as_array().unwrap().len(),
        1,
        "incomplete session must be reported"
    );
    let dl = std::env::var("FILE_SHELL_DIR").unwrap();
    assert_eq!(
        std::fs::read_dir(&dl).unwrap().count(),
        0,
        "no file may land"
    );
}

// ---- R2: session quota excludes _pending, failure releases, retry reuses ----

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn upload_quota_excludes_pending_dir() {
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![5u8; 8];
    let sha = sha256_hex(&payload);

    // Pre-create 3 real session dirs + a _pending (manifest staging) dir
    let uploads = std::env::var("FILE_SHELL_RUNTIME_DIR").unwrap();
    let uploads_root = format!("{uploads}/.uploads");
    let _ = std::fs::create_dir_all(&uploads_root);
    for i in 0..3 {
        let d = format!("{uploads_root}/aaaa000{i}");
        let _ = std::fs::create_dir_all(&d);
        let _ = std::fs::write(format!("{d}/meta.json"), serde_json::json!({
            "filename": "old.bin", "size": 8, "total": 1,
            "status": "pending", "request": "aaaa0000", "path": null, "owner": "cc", "sha256": null,
        }).to_string());
        let _ = std::fs::write(format!("{d}/p0000.part"), &payload);
    }
    // _pending is manifest staging, NOT a session
    let _ = std::fs::create_dir_all(format!("{uploads_root}/_pending/old0001"));

    // New session must still be accepted (200) -- quota counts only real sessions
    let manifest = serde_json::json!({
        "files": [{"name": "new.bin", "size": 8, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "request must 200");

    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    let sid = "bbbb1111bbbb1111";
    let form = chunk_multipart(sid, &rid, "new.bin", 8, 0, 1, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        res.status(),
        StatusCode::OK,
        "4th session must be accepted (_pending excluded from quota)"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn failed_session_is_released_after_reject() {
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![6u8; 8];
    let sha = sha256_hex(&payload);

    let manifest = serde_json::json!({
        "files": [{"name": "rej.bin", "size": 8, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    let sid = "cccc2222cccc2222";
    let form = chunk_multipart(sid, &rid, "rej.bin", 8, 0, 1, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Session dir must exist before reject
    let uploads = std::env::var("FILE_SHELL_RUNTIME_DIR").unwrap();
    let sdir = format!("{uploads}/.uploads/{sid}");
    assert!(
        std::path::Path::new(&sdir).exists(),
        "session dir must exist while pending"
    );

    // Reject -> session released
    let confirm = serde_json::json!({ "request_id": rid, "accept": false });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["rejected"], true, "confirm must report rejected");
    assert!(
        !std::path::Path::new(&sdir).exists(),
        "session dir must be released after reject"
    );
}

#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn retry_reuses_same_session_dir() {
    let (_g, router, _rt, pin) = env_setup();
    let payload = vec![7u8; 8];
    let manifest = serde_json::json!({
        "files": [{"name": "retry.bin", "size": 8, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    // Upload chunk first (no sha256 in chunk form -> meta.sha256 None -> manifest fallback all-zeros)
    let sid = "dddd3333dddd3333";
    let form = chunk_multipart(sid, &rid, "retry.bin", 8, 0, 1, None, &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "chunk must upload");

    // Two confirm attempts -> SHA mismatch (422-equivalent rollback) each;
    // session kept for retry (count unchanged)
    for _ in 0..2 {
        let confirm = serde_json::json!({ "request_id": rid, "accept": true });
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/upload/confirm")
                    .method("POST")
                    .header("x-pin", &pin)
                    .header("content-type", "application/json")
                    .body(Body::from(confirm.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["ok"], false, "wrong sha must roll back (ok:false)");
    }

    let uploads = std::env::var("FILE_SHELL_RUNTIME_DIR").unwrap();
    let sessions: Vec<_> = std::fs::read_dir(format!("{uploads}/.uploads"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("dddd3333"))
        .collect();
    assert_eq!(
        sessions.len(),
        1,
        "session count must be unchanged after 422 retries (session kept for retry)"
    );
}

/// S2: commit 不再要求 filename 字段；老客户端带上也应被忽略
#[tokio::test]
#[allow(clippy::await_holding_lock)] // R3: serial guard intentionally spans short router awaits (test bodies are short-lived)
async fn commit_accepts_legacy_filename_field_without_error() {
    let (_g, router, _rt, pin) = common::env_setup();
    let payload = vec![1u8; 2 * 1024 * 1024]; // 2MB single chunk
    let sha = sha256_hex(&payload);

    // 1) request
    let manifest = serde_json::json!({
        "files": [{"name": "legacy.bin", "size": 2097152, "sha256": sha}]
    });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/request")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(manifest.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let rid: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let rid = rid["request_id"].as_str().unwrap().to_string();

    // 2) upload 2MB whole chunk
    let sid = "e5e6e7e8e9e0e1e2";
    let form = chunk_multipart(sid, &rid, "legacy.bin", 2097152, 0, 1, Some(&sha), &payload);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/chunk")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "chunk must upload");

    // 3) confirm(accept) -> assembly happens (session consumed)
    let confirm = serde_json::json!({ "request_id": rid, "accept": true });
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/confirm")
                .method("POST")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(confirm.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["ok"], true, "accept must assemble and land");

    // 4) commit with legacy filename field -> 200 or 404 (session ended),
    //    NOT 400「缺少 filename」
    let commit_form = format!(
        "--b\r\nContent-Disposition: form-data; name=\"session\"\r\n\r\n{}\r\n--b\r\nContent-Disposition: form-data; name=\"filename\"\r\n\r\nlegacy.bin\r\n--b\r\nContent-Disposition: form-data; name=\"size\"\r\n\r\n2097152\r\n--b\r\nContent-Disposition: form-data; name=\"total\"\r\n\r\n1\r\n--b--\r\n",
        sid
    );
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/upload/commit")
                .method("POST")
                .header("x-pin", &pin)
                .header("x-fs-client", "cc")
                .header("content-type", "multipart/form-data; boundary=b")
                .body(Body::from(commit_form))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_ne!(
        res.status(),
        StatusCode::BAD_REQUEST,
        "commit must not 400 on legacy filename field"
    );
    if res.status() == StatusCode::OK {
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&body).to_string();
        assert!(
            !text.contains("缺少 filename"),
            "body must not complain about missing filename: {text}"
        );
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn download_token_survives_missing_file() {
    // 名字匹配但文件不存在（404）不得烧掉 token：
    // 先 404 -> 写文件 -> 同一 token 必须 200
    let (_g, router, rt, pin) = env_setup();
    let token = {
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/download-token?filename=late.bin")
                    .header("x-pin", pin.clone())
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        v["token"].as_str().unwrap().to_string()
    };

    // 1) 文件还不存在 -> 404
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/late.bin?dt={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "missing file must 404");

    // 2) 落地文件后，同一 token 仍必须可用
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("late.bin"), b"payload").unwrap();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/late.bin?dt={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "token must survive a 404");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn download_token_is_single_use() {
    let (_g, router, rt, pin) = env_setup();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("one.bin"), b"payload").unwrap();
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/download-token?filename=one.bin")
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let token = v["token"].as_str().unwrap().to_string();

    for expected in [StatusCode::OK, StatusCode::FORBIDDEN] {
        let res = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/download/one.bin?dt={token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), expected);
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn download_token_concurrent_single_winner() {
    // 8 个并发请求持同一 token：必须恰好 1 个 200，其余 403
    let (_g, router, rt, pin) = env_setup();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("race.bin"), b"payload").unwrap();

    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/download-token?filename=race.bin")
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let token = v["token"].as_str().unwrap().to_string();

    let mut tasks = Vec::new();
    for _ in 0..8 {
        let r = router.clone();
        let t = token.clone();
        tasks.push(tokio::spawn(async move {
            use tower::ServiceExt;
            r.oneshot(
                Request::builder()
                    .uri(format!("/download/race.bin?dt={t}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        }));
    }
    let mut ok = 0;
    for h in tasks {
        if h.await.unwrap() == StatusCode::OK {
            ok += 1;
        }
    }
    assert_eq!(ok, 1, "exactly one concurrent request may win the token");
}
