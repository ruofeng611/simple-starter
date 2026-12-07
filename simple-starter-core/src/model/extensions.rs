//! # Application extension storage (AnyMap)
//!
//! Provides type-safe erased storage keyed by `std::any::TypeId`, allowing arbitrary
//! plugin-defined data to be mounted on `AppContext` so that plugins can share context while staying
//! decoupled.
//!
//! ---
//!
//! # 应用扩展存储（AnyMap）
//!
//! 提供基于 `std::any::TypeId` 的类型安全擦除存储，允许在 `AppContext` 上
//! 挂载任意插件自定义数据，实现插件间的上下文共享与解耦。

use std::any::{Any, TypeId};
use std::collections::HashMap;

/// Type-erased extension storage container.
///
/// Uses `TypeId` as the key and supports storing and retrieving any type that satisfies
/// `'static + Send`. This is the infrastructure for passing context between plugins.
///
/// ---
///
/// 类型擦除扩展存储容器。
///
/// 通过 `TypeId` 作为键，支持存储和检索任意满足 `'static + Send` 的类型。
/// 这是实现插件上下文传递的基础设施。
pub struct Extensions {
    map: HashMap<TypeId, Box<dyn Any + Send>>,
}

impl Extensions {
    /// Creates empty extension storage.
    ///
    /// ---
    ///
    /// 创建空的扩展存储。
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    /// Inserts an extension value.
    ///
    /// Returns the old value if a value of the same type already exists; otherwise returns `None`.
    ///
    /// ---
    ///
    /// 插入一个扩展值。
    ///
    /// 如果同类型已存在，返回旧值；否则返回 `None`。
    pub fn insert<T: Any + Send>(&mut self, val: T) -> Option<T> {
        let old = self.map.remove(&TypeId::of::<T>());
        self.map.insert(TypeId::of::<T>(), Box::new(val));
        old.and_then(|b| b.downcast::<T>().ok().map(|b| *b))
    }

    /// Returns an immutable reference to an extension.
    ///
    /// ---
    ///
    /// 获取不可变的扩展引用。
    pub fn get<T: Any + Send>(&self) -> Option<&T> {
        self.map.get(&TypeId::of::<T>())?.downcast_ref::<T>()
    }

    /// Returns a mutable reference to an extension.
    ///
    /// ---
    ///
    /// 获取可变的扩展引用。
    pub fn get_mut<T: Any + Send>(&mut self) -> Option<&mut T> {
        self.map.get_mut(&TypeId::of::<T>())?.downcast_mut::<T>()
    }

    /// Removes and returns the extension value of the given type.
    ///
    /// ---
    ///
    /// 移除并返回指定类型的扩展值。
    pub fn remove<T: Any + Send>(&mut self) -> Option<T> {
        let boxed = self.map.remove(&TypeId::of::<T>())?;
        boxed.downcast::<T>().ok().map(|b| *b)
    }

    /// Checks whether an extension of the given type is present.
    ///
    /// ---
    ///
    /// 检查是否包含指定类型的扩展。
    pub fn contains<T: Any + Send>(&self) -> bool {
        self.map.contains_key(&TypeId::of::<T>())
    }
}

impl Default for Extensions {
    fn default() -> Self {
        Self::new()
    }
}
