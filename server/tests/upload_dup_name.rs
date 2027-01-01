// server/tests/upload_dup_name.rs
// W2: 同一请求里两个同名文件必须都落暂存，不得互相覆盖
#![cfg(test)]
mod common;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

fn sha(s: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(s.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn two_files_same_name_in_one_request_must_both_land() {
    let (_g, router, _rt, pin) = env_setup();
    let body = format!(
        r#"{{"files":[{{"name":"dup.bin","size":5,"sha256":"{}"}},{{"name":"dup.bin","size":9,"sha256":"{}"}}]}}"#,
        sha("AAAA\n"),
        sha("BBBBBBBB\n")
    );
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/upload/request")
                .header("x-pin", &pin)
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let rid = v["request_id"].as_str().expect("request_id").to_string();

    let b = "XBOUND";
    let mut mp = String::new();
    mp.push_str(&format!(
        "--{b}\r\nContent-Disposition: form-data; name=\"request\"\r\n\r\n{rid}\r\n"
    ));
    for content in ["AAAA\n", "BBBBBBBB\n"] {
        mp.push_str(&format!("--{b}\r\nContent-Disposition: form-data; name=\"files\"; filename=\"dup.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n{content}\r\n"));
    }
    mp.push_str(&format!("--{b}--\r\n"));

    let res = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/upload")
                .header("x-pin", &pin)
                .header("content-type", format!("multipart/form-data; boundary={b}"))
                .body(Body::from(mp))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "两个同名文件都必须成功落暂存");

    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let staged: Vec<String> = v["staged"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect();
    assert_eq!(staged.len(), 2, "两个文件都要在 staged 里");
    assert_eq!(staged[0], "dup.bin");
    assert_eq!(staged[1], "dup(1).bin", "重名去重必须是 name(1).ext");
}
