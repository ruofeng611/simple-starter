//! # Configuration Loader
//!
//! Loads `application.toml` and the profile configuration from the filesystem,
//! merges them with the default configuration, expands `${VAR}` / `${VAR:default}`
//! environment placeholders in the final merged tree, and returns the result (which
//! `Application` stores and keeps as an `Arc<Value>`).
//! Configuration query and deserialization functions live in `utils::core_util`.
//!
//! ---
//!
//! # 配置加载器
//!
//! 负责从文件系统加载 `application.toml` 和 profile 配置，
//! 并与默认配置合并后展开最终配置树中的 `${VAR}` / `${VAR:default}` 环境变量占位符，
//! 返回结果（由 `Application` 存入 `Arc<Value>` 持有）。
//! 配置查询与反序列化函数位于 `utils::core_util`。

use crate::utils::inner_util::merge_toml_values;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::PathBuf;
use toml::Value;

/// Record of one environment placeholder resolved during configuration loading.
///
/// ---
///
/// 配置加载期间解析的一个环境变量占位符回执。
#[derive(Debug)]
pub(crate) struct PlaceholderResolution {
    pub(crate) config_path: String,
    pub(crate) env_var: String,
    pub(crate) used_default: bool,
}

/// Loads and merges the global configuration
///
/// Flow:
/// 1. Loads the user configuration (application.toml).
/// 2. If a profile is specified, loads application-{profile}.toml and merges it in.
/// 3. Merges the user configuration on top of the Application default configuration.
/// 4. Expands `${VAR}` / `${VAR:default}` placeholders in string values of the merged tree.
///
/// Returns the merged configuration together with the paths of the configuration files that were actually
/// found and loaded (in load order), and the placeholder resolution receipts, so that `Application` can
/// log them once tracing is initialized.
///
/// ---
///
/// 加载并合并全局配置
///
/// 流程：
/// 1. 加载用户配置（application.toml）。
/// 2. 若指定了 profile，则加载 application-{profile}.toml 并合并。
/// 3. 将用户配置合并到 Application 的默认配置之上。
/// 4. 展开合并后配置树字符串值中的 `${VAR}` / `${VAR:default}` 占位符。
///
/// 同时返回实际命中并加载的配置文件路径（按加载顺序）与占位符解析回执，
/// 供 `Application` 在日志系统就绪后补记来源日志。
pub(crate) fn global_config_load(
    default_config: Value,
) -> Result<(Value, Vec<PathBuf>, Vec<PlaceholderResolution>)> {
    let (user_config, config_files) = load_user_config()?;
    // 注意：merge_toml_values(base, overlay)，这里 base 是默认配置，overlay 是用户文件配置
    let mut final_config = merge_toml_values(default_config, user_config);

    // 占位符在最终合并后展开：被高层配置覆盖掉的占位符不会被解析，也不会因缺少环境变量报错
    let mut placeholder_resolutions = Vec::new();
    expand_env_placeholders(&mut final_config, "", &mut placeholder_resolutions)?;

    Ok((final_config, config_files, placeholder_resolutions))
}

/// Recursively expands environment placeholders in all string values of the configuration tree.
///
/// Supported syntax (only in TOML string values, no recursive expansion):
/// - `${VAR}` — required; startup fails when `VAR` is unset or not valid Unicode.
/// - `${VAR:default}` — uses `default` when `VAR` is unset; an explicitly set empty value is kept.
/// - `$${` — escapes a literal `${`.
///
/// ---
///
/// 递归展开配置树所有字符串值中的环境变量占位符。
///
/// 语法（仅作用于 TOML 字符串值，不递归展开解析结果）：
/// - `${VAR}`：必填，变量未设置或非合法 Unicode 时启动失败。
/// - `${VAR:default}`：变量未设置时使用默认值；显式设置为空字符串时保留空值。
/// - `$${`：转义为字面量 `${`。
fn expand_env_placeholders(
    value: &mut Value,
    path: &str,
    resolutions: &mut Vec<PlaceholderResolution>,
) -> Result<()> {
    match value {
        Value::Table(table) => {
            for (key, child) in table.iter_mut() {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                expand_env_placeholders(child, &child_path, resolutions)?;
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter_mut().enumerate() {
                let child_path = format!("{path}[{index}]");
                expand_env_placeholders(child, &child_path, resolutions)?;
            }
        }
        Value::String(text) => {
            if text.contains("${") {
                *text = expand_env_placeholders_in_string(text, path, resolutions)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Expands environment placeholders inside one configuration string value.
///
/// ---
///
/// 展开单个配置字符串值中的环境变量占位符。
fn expand_env_placeholders_in_string(
    input: &str,
    config_path: &str,
    resolutions: &mut Vec<PlaceholderResolution>,
) -> Result<String> {
    let mut output = String::with_capacity(input.len());
    let mut segment_start = 0;
    let mut index = 0;
    let bytes = input.as_bytes();

    while index < bytes.len() {
        if bytes[index] == b'$' {
            // `$${` 转义为字面量 `${`（其余 `$` 原样保留，避免误伤密码等含 `$` 的值）
            if input[index..].starts_with("$${") {
                output.push_str(&input[segment_start..index]);
                output.push_str("${");
                index += 3;
                segment_start = index;
                continue;
            }

            if input[index..].starts_with("${") {
                output.push_str(&input[segment_start..index]);
                let body_start = index + 2;
                let Some(offset) = input[body_start..].find('}') else {
                    bail!(
                        "Unclosed environment variable placeholder in configuration value at '{}'",
                        display_config_path(config_path)
                    );
                };
                let body_end = body_start + offset;
                let placeholder = &input[body_start..body_end];
                let (env_name, default_value) = match placeholder.split_once(':') {
                    Some((name, default)) => (name, Some(default)),
                    None => (placeholder, None),
                };
                if env_name.is_empty() {
                    bail!(
                        "Empty environment variable name in configuration placeholder at '{}'",
                        display_config_path(config_path)
                    );
                }

                let used_default = match std::env::var(env_name) {
                    Ok(value) => {
                        output.push_str(&value);
                        false
                    }
                    Err(std::env::VarError::NotPresent) => match default_value {
                        Some(default) => {
                            output.push_str(default);
                            true
                        }
                        None => bail!(
                            "Missing environment variable '{}' required by configuration placeholder at '{}'",
                            env_name,
                            display_config_path(config_path)
                        ),
                    },
                    Err(std::env::VarError::NotUnicode(_)) => bail!(
                        "Environment variable '{}' required by configuration placeholder at '{}' is not valid Unicode",
                        env_name,
                        display_config_path(config_path)
                    ),
                };
                record_placeholder_resolution(resolutions, config_path, env_name, used_default);
                index = body_end + 1;
                segment_start = index;
                continue;
            }
        }
        index += 1;
    }

    output.push_str(&input[segment_start..]);
    Ok(output)
}

/// Records one resolved placeholder per (configuration path, environment variable) pair.
///
/// ---
///
/// 按（配置路径、环境变量）组合记录占位符解析回执。
fn record_placeholder_resolution(
    resolutions: &mut Vec<PlaceholderResolution>,
    config_path: &str,
    env_name: &str,
    used_default: bool,
) {
    if !resolutions
        .iter()
        .any(|item| item.config_path == config_path && item.env_var == env_name)
    {
        resolutions.push(PlaceholderResolution {
            config_path: config_path.to_string(),
            env_var: env_name.to_string(),
            used_default,
        });
    }
}

/// Formats a configuration path for error messages.
///
/// ---
///
/// 格式化错误信息中使用的配置路径。
fn display_config_path(path: &str) -> &str {
    if path.is_empty() { "<root>" } else { path }
}

/// Loads the user configuration files
///
/// ---
///
/// 加载用户配置文件
fn load_user_config() -> Result<(Value, Vec<PathBuf>)> {
    // 1. 加载基础配置 application.toml
    let (base_config, base_path) = load_toml_file("application.toml")?;
    let mut config_files = Vec::new();
    if let Some(path) = base_path {
        config_files.push(path);
    }

    // 2. 确定 Profile (优先级: SIMPLE_STARTER_PROFILE > 配置文件)
    let profile = std::env::var("SIMPLE_STARTER_PROFILE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            base_config
                .get("app")
                .and_then(|app| app.get("profile"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

    // 3. 如果有 Profile，加载对应文件并合并
    if let Some(profile_name) = profile
        && !profile_name.is_empty()
    {
        let profile_filename = format!("application-{}.toml", profile_name);
        let (profile_config, profile_path) = load_toml_file(&profile_filename)?;
        if let Some(path) = profile_path {
            config_files.push(path);
        }
        return Ok((merge_toml_values(base_config, profile_config), config_files));
    }

    Ok((base_config, config_files))
}

/// Loads a single TOML file from the standard locations
///
/// Lookup order:
/// 1. The `SIMPLE_STARTER_CONFIG_DIR` environment variable
/// 2. `./resources/`
/// 3. `<exe_dir>/resources/`
///
/// Returns the loaded value and the matched path (`None` when no candidate exists).
///
/// ---
///
/// 从标准路径加载单个 TOML 文件
///
/// 查找顺序：
/// 1. `SIMPLE_STARTER_CONFIG_DIR` 环境变量
/// 2. `./resources/`
/// 3. `<exe_dir>/resources/`
///
/// 返回加载结果及其命中的路径（所有候选均不存在时为 `None`）。
fn load_toml_file(filename: &str) -> Result<(Value, Option<PathBuf>)> {
    let mut candidate_paths = Vec::new();

    // 1. 检查环境变量
    if let Ok(config_dir) = std::env::var("SIMPLE_STARTER_CONFIG_DIR") {
        candidate_paths.push(PathBuf::from(config_dir).join(filename));
    }

    // 2. 检查当前工作目录
    if let Ok(current_dir) = std::env::current_dir() {
        candidate_paths.push(current_dir.join("resources").join(filename));
    }

    // 3. 检查可执行文件目录
    if let Ok(exe_path) = std::env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
    {
        candidate_paths.push(exe_dir.join("resources").join(filename));
    }

    // 4. 遍历查找
    let path = candidate_paths.into_iter().find(|p| p.exists());

    match path {
        Some(p) => {
            let content = fs::read_to_string(&p)
                .with_context(|| format!("Failed to read TOML file '{}'", p.display()))?;
            let value: Value = toml::from_str(&content)
                .with_context(|| format!("Failed to parse TOML file '{}'", p.display()))?;
            Ok((value, Some(p)))
        }
        None => {
            // 文件不存在视为正常，返回空配置
            Ok((Value::Table(toml::value::Table::new()), None))
        }
    }
}
