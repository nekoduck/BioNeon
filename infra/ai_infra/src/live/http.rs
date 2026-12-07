//! 仅是 HTTP 客户端的装配（代理与根证书），不含任何 Jev / LLM 协议逻辑。
//!
//! Jev 与 LLM 两份实现的请求 / 回包处理各自独立（方案“各写一份”）；这里只负责造一个
//! reqwest 阻塞客户端：默认读环境里的代理设置和系统根证书，玩家机器上就是普通直连 HTTPS。

use std::time::Duration;

/// 造一个阻塞 HTTP 客户端。
///
/// - 代理：reqwest 默认读 `HTTPS_PROXY` / `NO_PROXY` 等环境变量；
/// - 根证书：`rustls-tls-native-roots` 默认加载系统根证书；若环境变量指到一份额外的
///   CA bundle（受管沙箱里的代理 CA），也一并加进来。玩家机器上这些变量不存在，就只用系统根。
pub fn blocking_client(timeout: Duration) -> reqwest::blocking::Client {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(timeout)
        // 用通用客户端名，绝不带用户或项目信息。
        .user_agent("bioneon/0.1");
    for cert in extra_root_certs() {
        builder = builder.add_root_certificate(cert);
    }
    builder
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

/// 从常见 CA 环境变量里读额外根证书（有就加，没有就算了）。
fn extra_root_certs() -> Vec<reqwest::Certificate> {
    const CA_ENV_VARS: [&str; 3] = ["SSL_CERT_FILE", "CARGO_HTTP_CAINFO", "REQUESTS_CA_BUNDLE"];
    let mut seen_path = None;
    for var in CA_ENV_VARS {
        if let Ok(path) = std::env::var(var)
            && !path.trim().is_empty()
        {
            seen_path = Some(path);
            break;
        }
    }
    let Some(path) = seen_path else {
        return Vec::new();
    };
    let Ok(pem) = std::fs::read(&path) else {
        return Vec::new();
    };
    reqwest::Certificate::from_pem_bundle(&pem).unwrap_or_default()
}
