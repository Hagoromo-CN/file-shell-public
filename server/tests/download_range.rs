// download_range.rs -- T05: Range 请求可用同一 token 多次；整文件 GET 仍一次性
mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::env_setup;
use tower::ServiceExt;

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn range_reuse_does_not_burn_token() {
    let (_g, local, rt, pin) = env_setup();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("r.bin"), vec![7u8; 16]).unwrap();

    // 取 token
    let res = local
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/download-token?filename=r.bin")
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let tok = v["token"].as_str().unwrap().to_string();

    // 两次 Range 都必须 206
    for r in ["bytes=0-3", "bytes=4-7"] {
        let st = local
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/download/r.bin?dt={tok}"))
                    .header("range", r)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status();
        assert_eq!(st, StatusCode::PARTIAL_CONTENT, "range {r} must be 206");
    }

    // 整文件 GET 仍然一次性：第一次 200，第二次 403
    let first = local
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/r.bin?dt={tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(first, StatusCode::OK);
    let second = local
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/r.bin?dt={tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(second, StatusCode::FORBIDDEN, "full GET must stay one-time");
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn token_is_bound_to_filename() {
    let (_g, local, rt, pin) = env_setup();
    let dl = rt.path().join("downloads");
    std::fs::create_dir_all(&dl).unwrap();
    std::fs::write(dl.join("a.bin"), b"x").unwrap();
    std::fs::write(dl.join("b.bin"), b"y").unwrap();

    let res = local
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/download-token?filename=a.bin")
                .header("x-pin", pin.clone())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
    let tok: String = serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let st = local
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/download/b.bin?dt={tok}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
        .status();
    assert_eq!(st, StatusCode::FORBIDDEN);
}
