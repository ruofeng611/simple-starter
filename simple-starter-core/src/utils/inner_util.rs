//! # Internal utilities (framework-private helper functions)
//!
//! Pure functions shared by the assembly flows: configuration merging, registration
//! index construction, short type names and cycle detection.
//! All of them are `pub(crate)` and are not exposed publicly.
//!
//! ---
//!
//! # 内部工具（框架私有辅助函数）
//!
//! 各装配流程共用的纯函数：配置合并、注册索引构建、类型短名、环检测。
//! 均为 `pub(crate)`，不对外暴露。

use crate::model::component::{ComponentProcessor, TraitImplRegistration};
use std::any::TypeId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Display;
use std::hash::Hash;
use toml::Value;

/// Deeply merges TOML values
///
/// Overlays the configuration in `overlay` onto `base`. If both are tables, they are
/// merged recursively.
///
/// ---
///
/// 深度合并 TOML 值
///
/// 将 `overlay` 中的配置覆盖到 `base` 上。如果两者都是 Table，则递归合并。
pub(crate) fn merge_toml_values(mut base: Value, overlay: Value) -> Value {
    match (base.as_table_mut(), overlay.as_table()) {
        (Some(base_map), Some(overlay_map)) => {
            for (key, overlay_val) in overlay_map {
                match base_map.get(key) {
                    Some(base_val) => {
                        let merged = merge_toml_values(base_val.clone(), overlay_val.clone());
                        base_map.insert(key.clone(), merged);
                    }
                    None => {
                        base_map.insert(key.clone(), overlay_val.clone());
                    }
                }
            }
            base
        }
        _ => overlay,
    }
}

/// Builds the trait implementation index: trait_type_id → all implementing concrete types
///
/// Walks every `TraitImplRegistration` collected by inventory and groups the implementing
/// types by trait. Shared by component loading (trait dependency expansion during graph
/// construction) and conditional registration (the ConditionContext snapshot).
///
/// ---
///
/// 构建 trait 实现索引：trait_type_id → 所有实现的具体类型
///
/// 遍历 inventory 全量 `TraitImplRegistration`，按 trait 分组取实现类型。
/// 供组件加载（建图阶段 trait 依赖展开）与条件注册（ConditionContext 快照）共用。
pub(crate) fn build_trait_impl_index() -> HashMap<TypeId, Vec<TypeId>> {
    let mut index: HashMap<TypeId, Vec<TypeId>> = HashMap::new();
    for reg in inventory::iter::<TraitImplRegistration> {
        index
            .entry(reg.trait_type_id)
            .or_default()
            .push(reg.impl_type_id);
    }
    index
}

/// Builds the implementation-type registration index: impl_type_id → matching trait
/// implementation registrations (one-to-many)
///
/// Walks every `TraitImplRegistration` collected by inventory and groups the registrations
/// by implementing type (including the accessor). It lets `populate_trait_obj_cache` query
/// directly by component concrete type instead of linearly scanning all registrations each
/// time. One component type may register several trait implementations, hence a list per
/// type.
///
/// ---
///
/// 构建实现类型注册索引：impl_type_id → 匹配的 trait 实现注册列表（一对多）
///
/// 遍历 inventory 全量 `TraitImplRegistration`，按实现类型分组保留注册项
/// （含 accessor）。供 `populate_trait_obj_cache` 按组件具体类型直接查询，
/// 替代每次对全量注册的线性扫描。一个组件类型可注册多个 trait 实现，故值为列表。
pub(crate) fn build_impl_registration_index() -> HashMap<TypeId, Vec<&'static TraitImplRegistration>>
{
    let mut index: HashMap<TypeId, Vec<&'static TraitImplRegistration>> = HashMap::new();
    for reg in inventory::iter::<TraitImplRegistration> {
        index.entry(reg.impl_type_id).or_default().push(reg);
    }
    index
}

/// Scans the container repository to build a component name snapshot and a concrete type index
///
/// The component type is taken from the processor itself (`ComponentProcessor::type_id`)
/// rather than from the repository key, covering all registered components. The snapshot is
/// precomputed so that dependency expansion during graph construction can query it directly,
/// avoiding repeated repository scans along the dependency expansion path (the snapshot
/// semantics match the registration phase). Shared by component loading (the graph index,
/// called after filtering) and conditional registration (the ConditionContext snapshot,
/// called before filtering).
///
/// ---
///
/// 扫描容器仓库构建 组件名快照 + 具体类型索引
///
/// 组件类型取自处理器本身（`ComponentProcessor::type_id`），而非仓库 key。
/// 覆盖全部已注册组件。预计算快照，建图展开依赖时直接查询，
/// 避免依赖展开路径上重复扫描仓库（快照语义与注册期一致）。
/// 供组件加载（建图索引，过滤后调用）与条件注册（ConditionContext 快照，过滤前调用）共用。
pub(crate) fn build_component_indexes(
    repository: &HashMap<String, Box<dyn ComponentProcessor>>,
) -> (HashSet<String>, HashMap<TypeId, Vec<String>>) {
    let mut names = HashSet::new();
    let mut type_index: HashMap<TypeId, Vec<String>> = HashMap::new();
    for (name, processor) in repository.iter() {
        // 完全限定语法：ComponentProcessor: Any，需消除 Any::type_id 歧义；显式解引用 Box
        let type_id = ComponentProcessor::type_id(&**processor);
        names.insert(name.clone());
        type_index.entry(type_id).or_default().push(name.clone());
    }
    (names, type_index)
}

/// Returns the short name of a type (with the namespace stripped)
///
/// ---
///
/// 获取类型的简短名称（去掉命名空间）
pub(crate) fn get_short_type_name<T: ?Sized + 'static>() -> String {
    let full_name = std::any::type_name::<T>();
    full_name
        .split("::")
        .last()
        .unwrap_or(full_name)
        .to_string()
}

/// Finds a circular dependency path in the graph
///
/// Used to produce a readable error message when the topological sort fails.
/// Graph edges point from a dependency → its dependents, and the output is reversed into
/// the **dependency direction** (X -> Y means X depends on Y), matching the injection
/// declarations in the code one-to-one
/// (for example, A -> B -> A means A depends on B and B depends on A).
///
/// ---
///
/// 寻找图中的循环依赖路径
///
/// 用于在拓扑排序失败时，生成易读的错误信息。
/// 图边方向为 依赖项 → 依赖者，输出时反转为**依赖方向**
/// （X -> Y 表示 X 依赖 Y），与代码中的注入声明一一对应
/// (例如: A -> B -> A 表示 A 依赖 B、B 依赖 A)。
pub(crate) fn find_cycle_path<T>(
    graph: &HashMap<T, Vec<T>>,
    in_degree: &HashMap<T, usize>,
) -> String
where
    T: Eq + Hash + Clone + Display,
{
    // 1. 找出所有入度不为 0 的节点（环成员或依赖环的节点）
    let remaining_nodes: Vec<T> = in_degree
        .iter()
        .filter(|(_, deg)| **deg > 0)
        .map(|(k, _)| k.clone())
        .collect();

    // 2. 从每个剩余节点出发迭代 DFS 搜索环（每个起点独立搜索，
    //    覆盖"环外节点依赖环内节点"导致的非环起点情况）
    for start_node in &remaining_nodes {
        if let Some(mut cycle) = dfs_find_cycle(start_node, graph, in_degree) {
            // 搜索路径沿 依赖项 → 依赖者 方向，反转为依赖方向后输出
            //（环首尾闭合，反转后仍是环）
            cycle.reverse();
            return cycle
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(" -> ");
        }
    }

    format!(
        "Complex cycle detected: {:?}",
        remaining_nodes
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
    )
}

/// Cycle search: iterative DFS (a deque simulates the stack, tail-in/tail-out = LIFO)
///
/// An explicit stack holds the call frames, avoiding recursion stack overflow on very long
/// dependency chains.
/// A stack frame = (current node, index of the next neighbor to inspect): after a frame is
/// popped, if there are still unchecked neighbors, the index is advanced and the frame is
/// pushed back together with the neighbor frame; once the neighbors are exhausted the search
/// backtracks (pops the path and removes the visited mark).
///
/// The search travels along the graph edges (dependency → dependent), so the returned cycle
/// path follows that edge direction; `find_cycle_path` reverses it into the dependency
/// direction before printing.
///
/// ---
///
/// 环搜索：迭代式 DFS（双端队列模拟栈，尾进尾出 = 后进先出）
///
/// 显式栈保存调用帧，避免依赖链极长时递归栈溢出。
/// 栈帧 = (当前节点, 下一个待检查的邻居下标)：帧弹出后若还有未检查的
/// 邻居，则推进下标放回帧并压入邻居帧；邻居耗尽则回溯（弹路径、摘访问标记）。
///
/// 沿图的边（依赖项 → 依赖者）行进，返回的环路径为该边方向；
/// `find_cycle_path` 输出前会反转为依赖方向。
fn dfs_find_cycle<T>(
    start: &T,
    graph: &HashMap<T, Vec<T>>,
    in_degree: &HashMap<T, usize>,
) -> Option<Vec<T>>
where
    T: Eq + Hash + Clone,
{
    // visited：当前 DFS 路径上的节点（回溯时移除，保证环检测按路径判定）
    let mut visited: HashSet<T> = HashSet::new();
    // path：当前 DFS 路径（发现环时截取环段用于报错）
    let mut path: Vec<T> = Vec::new();
    // 显式栈：帧 = (节点, 下一个待检查的邻居下标)
    let mut stack: VecDeque<(T, usize)> = VecDeque::new();

    visited.insert(start.clone());
    path.push(start.clone());
    stack.push_back((start.clone(), 0));

    while let Some((node, idx)) = stack.pop_back() {
        let neighbors = graph.get(&node).map(|list| list.as_slice()).unwrap_or(&[]);

        if idx < neighbors.len() {
            // 还有未检查的邻居：推进下标后放回帧，再压入邻居帧
            let neighbor = neighbors[idx].clone();
            stack.push_back((node, idx + 1));

            if in_degree.get(&neighbor).copied().unwrap_or(0) > 0 {
                if visited.contains(&neighbor) {
                    // 邻居在当前路径上 → 发现环，截取环段
                    if let Some(pos) = path.iter().position(|x| x == &neighbor) {
                        let mut cycle = path[pos..].to_vec();
                        cycle.push(neighbor);
                        return Some(cycle);
                    }
                } else {
                    visited.insert(neighbor.clone());
                    path.push(neighbor.clone());
                    stack.push_back((neighbor, 0));
                }
            }
        } else {
            // 邻居耗尽：回溯，弹出路径与访问标记
            path.pop();
            visited.remove(&node);
        }
    }

    None
}
