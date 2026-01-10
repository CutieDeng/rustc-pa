# 技术方案概览

## 目标
- 提供在编译阶段安全、显式地绕过字段可见性限制的机制。
- 支持读取私有字段或获取字段指针，避免手算偏移并适配布局变化。
- 以编译器 wrapper 实现，无需 patch rustc 源码。

## 组件结构
- `crates/priv_access`: 暴露占位宏 `priv_access!`、`priv_field_ptr!` 以及占位函数/trait。
  - 计算字段名 FNV-1a 指纹（`field_hash`）并写入宏的 const 泛型参数。
  - 占位函数默认 panic，需由 wrapper 重写。
- `crates/priv_access_driver`: 基于 `rustc_driver`/`rustc_interface` 的编译器 wrapper。
  - 注册自定义 `mir_built` 查询，扫描 MIR terminator 中的占位函数调用。
  - 解析 const 泛型得到字段指纹，匹配目标类型字段索引/类型，构造字段投影。
  - 将调用重写为：
    - `priv_field_ptr!` → `Rvalue::RawPtr` 指向字段；保持 & / &mut 可变性。
    - `priv_access!` → `Rvalue::Use(Operand::Copy)` 读取字段；要求字段类型实现 `Copy`。
  - 若类型非 struct、字段未找到或 hash 冲突等情况，发出编译错误并跳过重写。
- Fixtures（`tests/fixtures/priv_access_example`）：演示私有字段读写与集成测试。

## 数据与控制流（简述）
1) 用户代码调用宏 → 展开为占位函数 + const 字段指纹。
2) MIR 构建后，wrapper 的自定义查询遍历 terminator，识别占位函数。
3) 根据父类型与字段指纹解析字段位置，生成字段投影 place。
4) 重写为对应的 MIR 赋值语句，再跳转到原目标 basic block。

## 关键约束与安全守卫
- 仅支持 struct（非 union/enum）；hash 冲突直接报错。
- `priv_access!` 只读：字段类型必须 `Copy`；写访问需通过指针自行处理且处于 `unsafe`。
- 基指针类型决定返回指针可变性：`&T`/`*const T` → `*const F`，`&mut T`/`*mut T` → `*mut F`。
- 未被 wrapper 处理时，调用将 panic，提醒必须通过 `RUSTC_WRAPPER` 使用。

## 依赖与兼容性
- 依赖 nightly Rust（`#![feature(rustc_private)]`）。
- 通过 `rust-toolchain.toml` 固定工具链版本；更新需重新验证 MIR 重写和字段匹配逻辑。

## 测试策略
- 集成测试：在 fixtures workspace 里以 `RUSTC_WRAPPER=priv_access_driver` 运行 `cargo test`，验证读/写私有字段行为。
- 错误路径：字段缺失、类型不匹配、非 struct、字段非 `Copy` 等会产生编译错误，方便审计。
