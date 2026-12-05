//! netinfo.rs — 找出"别的设备该用哪个地址访问我"
//!
//! 为什么需要这个文件？
//!     一台电脑往往有好几张网卡（有线、Wi-Fi、热点、虚拟网卡……），
//!     开了热点之后，真正能让对方连进来的只有热点那张网卡的 IP。
//!     所以要把所有候选地址都列出来，界面上全部显示，让用户挑能连通的那个。
//!
//! 全部用标准库 + hostname crate，不需要管理员权限，跨平台。

use std::net::{IpAddr, ToSocketAddrs, UdpSocket};

/// 探测"默认出口"网卡的 IP。
///
/// 原理：创建一个 UDP socket 并 connect 到公网地址，
/// 这一步【不会真的发出任何数据包】，只是让操作系统查一次路由表，
/// 决定"如果要发往外网，该走哪张网卡"。然后问这个 socket
/// 它被绑定到了哪个本地 IP —— 那就是默认出口网卡的地址。
fn ip_by_udp_probe() -> Vec<String> {
    let mut sock = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    if sock.connect("8.8.8.8:53").is_err() {
        return Vec::new();
    }
    match sock.local_addr() {
        Ok(addr) => vec![addr.ip().to_string()],
        Err(_) => Vec::new(),
    }
}

/// 通过主机名反查所有 IPv4 地址（兜底手段）。
///
/// 当机器完全没有外网路由时（比如两台电脑直连、热点没共享网络），
/// UDP 探测会失败，但主机名解析通常还能列出各张网卡的地址。
fn ip_by_hostname() -> Vec<String> {
    let Ok(hostname) = hostname::get() else {
        return Vec::new();
    };
    let hostname = hostname.to_string_lossy().into_owned();
    let mut found = Vec::new();
    if let Ok(ips) = format!("{hostname}:0").to_socket_addrs() {
        for addr in ips {
            let s = addr.ip().to_string();
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }
    found
}

/// 过滤掉没法用来互访的地址。
fn is_usable(ip: &str) -> bool {
    if ip.starts_with("127.") {
        return false; // 回环地址，只有自己能看到
    }
    if ip.starts_with("169.254.") {
        return false; // APIPA：网卡没拿到 DHCP 地址时系统自动编的，等于"没网"
    }
    if ip.is_empty() {
        return false;
    }
    // 第一版只做 IPv4（降低复杂度）
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) => true,
        _ => false,
    }
}

/// 返回本机所有可供局域网访问的 IPv4 地址，按可靠性排序。
/// 第一个通常就是对方该访问的那个。
pub fn get_local_ips() -> Vec<String> {
    let mut candidates = Vec::new();
    for ip in ip_by_udp_probe().iter().chain(ip_by_hostname().iter()) {
        if is_usable(ip) && !candidates.contains(ip) {
            candidates.push(ip.clone());
        }
    }
    candidates
}

/// 本机计算机名，用于在界面上显示"我是谁"。
pub fn get_hostname() -> String {
    hostname::get()
        .ok()
        .and_then(|h| h.into_string().ok())
        .unwrap_or_else(|| "未知设备".to_string())
}
