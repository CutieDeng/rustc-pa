# 技术原理与实现说明

## 核心思路
- 提供两个“受控越权”能力：读取私有字段（只读）与获取字段指针（读/写均可）。
- 采用 **rustc wrapper**（计划命名为 `rustc-pa`）在 MIR 层改写占位调用，避免修改上游 rustc 源码。
- 通过字段名哈希（FNV-1a）在编译期锁定字段位置，避免硬编码 offset，自动适配布局变化。

## 实现流程（面向编译器开发者）
1) **占位宏展开**（`crates/priv_access`）
   - `priv_access!` / `priv_field_ptr!` 展开为占位函数调用，携带父类型、字段名以及 const 字段哈希。
   - 占位函数在运行时会 `panic!`，确保必须经过 wrapper 处理。
2) **MIR 构建后的重写**（`crates/priv_access_driver`）
   - 覆写 `mir_built` 查询，遍历 terminator 的 `Call`，匹配占位函数全路径。
   - 从泛型实参读取字段哈希（const u64），解析父类型 `TypePath`，仅接受 struct（非 union/enum）。
   - 在 variant 字段上按哈希匹配字段名；缺失或冲突直接报错。
   - 基于调用实参的 place 构造字段投影 `Deref -> Field(idx)`，并从基指针推断可变性：`&T`/`*const T` → `*const F`，`&mut T`/`*mut T` → `*mut F`。
   - 重写规则：
     - `priv_field_ptr!` → `Rvalue::RawPtr(mutability, field_place)`。
     - `priv_access!` → `Rvalue::Use(Operand::Copy(field_place))`，字段类型必须实现 `Copy`。
   - Terminator 改为 `Goto`，在 basic block 末尾插入赋值语句，保持控制流形状。
3) **防护与错误路径**
   - 非 struct、字段缺失、哈希冲突、字段非 `Copy`（针对只读）均在编译期报错。
   - 若 wrapper 未生效，占位函数 panic 以暴露配置错误。

## wrapper 方案的利弊
- **优点**：
  - 不需维护 rustc fork，独立二进制（计划名 `rustc-pa`），便于分发与替换。
  - 改动局限在 MIR 重写层，风险可控、易于审计。
- **缺点 / 维护成本**：
  - 依赖 rustc 私有 API（`rustc_driver`/`rustc_interface` 等），其内部接口会随上游版本变化。
  - 需要随 rustc 发布周期更新并重新验证；跨版本可能因内部 ABI 变化而失效。

## 稳定版策略与命名计划
- 当前实现以 nightly 构建，因为 `rustc_private` 仅在 nightly 提供可链接的 `rustc-dev` 组件；这并非 wrapper 必须 nightly，而是出于工具链可获取性的现实约束。
- 规划：针对选定的 **stable** 版本预编译并发布对应的 `rustc-pa` 二进制，用户无需 daily build、无需附加 `-Z` 参数，只需设置 `RUSTC_WRAPPER=rustc-pa`。
- 兼容性原则：`rustc-pa` 版本需与目标项目使用的 `rustc` 主版本一致；跨版本使用可能因内部布局/ABI 变化导致失败。
- 因 stable 渠道不提供 `rustc-dev`，发行流程会在构建阶段绑定匹配源码并产出可直接使用的二进制，而不是要求用户本地编译。

## 适用边界
- 仅处理 struct 字段；不支持 union/enum。
- `priv_access!` 仅读且字段需实现 `Copy`；写入应通过指针形式并在 `unsafe` 下完成。
- 字段匹配基于名称哈希；哈希冲突直接拒绝编译以避免歧义。

## 测试与验证
- 集成测试通过 fixtures workspace 以 `RUSTC_WRAPPER` 运行，覆盖私有字段读/写与错误路径（字段缺失、类型不符、非 Copy）。
