//! Whitelist definitions and matching logic.
//!
//! ---
//!
//! 白名单定义与匹配逻辑。

/// Whitelist entry.
///
/// Format rules:
/// - A `path` such as `/login` means an exact match
/// - A `path` such as `/login/*` means a prefix match on a path-segment boundary (`/login` and
///   `/login/...` match, `/login_admin` does not)
/// - When `method` is `Some("GET")` only that HTTP method matches; when it is `None` all methods match
///
/// ---
///
/// 白名单条目。
///
/// 格式规则：
/// - `path` 如 `/login` 表示精确匹配
/// - `path` 如 `/login/*` 表示按路径段边界的前缀匹配（匹配 `/login` 与 `/login/...`，不匹配 `/login_admin`）
/// - `method` 为 `Some("GET")` 时只匹配该 HTTP 方法；为 `None` 时匹配所有方法
#[derive(Debug, Clone)]
pub struct WhitelistEntry {
    pub method: Option<String>,
    pub path_pattern: String,
}

impl WhitelistEntry {
    /// Creates a new whitelist entry.
    ///
    /// ---
    ///
    /// 创建一个新的白名单条目。
    pub fn new(method: Option<&str>, path_pattern: impl Into<String>) -> Self {
        Self {
            method: method.map(|s| s.to_uppercase()),
            path_pattern: path_pattern.into(),
        }
    }

    /// Returns whether the request matches this whitelist rule.
    ///
    /// ---
    ///
    /// 判断请求是否命中当前白名单规则。
    pub fn matches(&self, method: &str, path: &str) -> bool {
        // 方法匹配（忽略大小写，避免热路径分配新 String）
        if let Some(ref m) = self.method
            && !m.eq_ignore_ascii_case(method)
        {
            return false;
        }

        // 路径匹配：`/*` 前缀匹配仅命中自身或其 `/` 子路径，避免 `/public/*` 误放行 `/public_secret`
        if let Some(prefix) = self.path_pattern.strip_suffix("/*") {
            match path.strip_prefix(prefix) {
                Some(rest) => rest.is_empty() || rest.starts_with('/'),
                None => false,
            }
        } else {
            self.path_pattern == path
        }
    }
}

/// Whitelist.
///
/// ---
///
/// 白名单集合。
#[derive(Debug, Clone, Default)]
pub struct Whitelist {
    entries: Vec<WhitelistEntry>,
}

impl Whitelist {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, method: Option<&str>, path_pattern: impl Into<String>) {
        self.entries.push(WhitelistEntry::new(method, path_pattern));
    }

    pub fn is_allowed(&self, method: &str, path: &str) -> bool {
        self.entries.iter().any(|e| e.matches(method, path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_prefix_requires_segment_boundary() {
        let entry = WhitelistEntry::new(Some("get"), "/public/*");
        assert!(entry.matches("GET", "/public"));
        assert!(entry.matches("get", "/public/"));
        assert!(entry.matches("GET", "/public/index.html"));
        assert!(!entry.matches("GET", "/public_secret"));
        assert!(!entry.matches("GET", "/publicAdmin/users"));
        assert!(!entry.matches("POST", "/public/index.html"));
    }

    #[test]
    fn root_wildcard_and_exact_match() {
        let root = WhitelistEntry::new(None, "/*");
        assert!(root.matches("DELETE", "/"));
        assert!(root.matches("POST", "/anything/here"));

        let exact = WhitelistEntry::new(Some("POST"), "/login");
        assert!(exact.matches("post", "/login"));
        assert!(!exact.matches("POST", "/login/extra"));
        assert!(!exact.matches("GET", "/login"));
    }
}
