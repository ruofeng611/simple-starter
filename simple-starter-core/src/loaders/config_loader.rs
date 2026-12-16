//! # Configuration Loader
//!
//! Loads `application.toml` and the profile configuration from the filesystem,
//! merges them with the default configuration, and returns the result (which
//! `Application` stores and keeps as an `Arc<Value>`).
//! Configuration query and deserialization functions live in `utils::core_util`.
//!
//! ---
//!
//! # 配置加载器
//!
//! 负责从文件系统加载 `application.toml` 和 profile 配置，
//! 并与默认配置合并后返回（由 `Application` 存入 `Arc<Value>` 持有）。
//! 配置查询与反序列化函数位于 `utils::core_util`。

use crate::utils::inner_util::merge_toml_values;
use anyhow::{Context, Result};
use std::fs;
use std::path::PathBuf;
use toml::Value;

/// Loads and merges the global configuration
///
/// Flow:
/// 1. Loads the user configuration (application.toml).
/// 2. If a profile is specified, loads application-{profile}.toml and merges it in.
/// 3. Merges the user configuration on top of the Application default configuration and returns the final configuration.
///
/// Returns the merged configuration together with the paths of the configuration files that were actually
/// found and loaded (in load order), so that `Application` can log them once tracing is initialized.
///
/// ---
///
/// 加载并合并全局配置
///
/// 流程：
/// 1. 加载用户配置（application.toml）。
/// 2. 若指定了 profile，则加载 application-{profile}.toml 并合并。
/// 3. 将用户配置合并到 Application 的默认配置之上，返回最终配置。
///
/// 同时返回实际命中并加载的配置文件路径（按加载顺序），供 `Application` 在日志系统就绪后补记来源日志。
pub(crate) fn global_config_load(default_config: Value) -> Result<(Value, Vec<PathBuf>)> {
    let (user_config, config_files) = load_user_config()?;
    // 注意：merge_toml_values(base, overlay)，这里 base 是默认配置，overlay 是用户文件配置
    let final_config = merge_toml_values(default_config, user_config);

    Ok((final_config, config_files))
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

    // 2. 确定 Profile (优先级: 环境变量 > 配置文件)
    let profile = std::env::var("APP_PROFILE")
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
/// 1. The `CONFIG_DIR` environment variable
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
/// 1. `CONFIG_DIR` 环境变量
/// 2. `./resources/`
/// 3. `<exe_dir>/resources/`
///
/// 返回加载结果及其命中的路径（所有候选均不存在时为 `None`）。
fn load_toml_file(filename: &str) -> Result<(Value, Option<PathBuf>)> {
    let mut candidate_paths = Vec::new();

    // 1. 检查环境变量
    if let Ok(config_dir) = std::env::var("CONFIG_DIR") {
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
