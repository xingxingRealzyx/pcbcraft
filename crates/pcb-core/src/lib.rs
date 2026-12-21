//! 文档模型、事务、undo/redo、空间索引、不变量检查。
//!
//! 约束：本 crate 不得依赖任何 UI 或渲染后端（ROADMAP L2）。
//!
//! 与 `pcb-ir` 的分工：`pcb-ir::Document` 是**可序列化的数据**，
//! 这里的 `EditorState` 是**编辑状态**（事务栈、脏区、选择）。

pub mod check;

/// 占位。Stage 2 填入真实的编辑状态与事务模型。
#[derive(Debug, Default)]
pub struct EditorState;
