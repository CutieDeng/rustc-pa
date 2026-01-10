# 使用手册

## 环境要求
- Rust nightly 工具链（由 `rust-toolchain.toml` 固定）。
- 已安装 Rust 工具链与 Cargo。

## 构建
```bash
# 在工作区根目录
cargo build -p priv_access_driver
```
生成的 wrapper 二进制位于 `target/debug/priv_access_driver`（Windows 为 `.exe`）。

## 作为 RUSTC_WRAPPER 使用
在待编译工程中设置环境变量，交由 wrapper 重写占位宏调用：
```bash
export RUSTC_WRAPPER=/path/to/priv_access_driver
export RUSTUP_TOOLCHAIN=nightly
cargo test   # 或 cargo build
```

## 宏用法示例
在 Cargo.toml 引用宏 crate（见 fixtures 示例）：
```toml
[dependencies]
priv_access = { path = "/path/to/rustc-pa/crates/priv_access" }
```

代码示例（读取/指针访问私有字段）：
```rust
use priv_access::{priv_access, priv_field_ptr};
use private_types::{PrivateBox, Pair};

unsafe {
    // 读取私有字段（字段类型需实现 Copy）
    let val: i32 = priv_access!(&boxed, private_types::PrivateBox, value);

    // 获取字段指针（& 得到 *const，&mut 得到 *mut）
    let ptr: *const i32 = priv_field_ptr!(&pair, private_types::Pair, right);
    let ptr_mut: *mut i32 = priv_field_ptr!(&mut pair, private_types::Pair, right);
}
```

## 语义与限制
- 仅支持 struct 字段；非 struct/union/enum 会报错。
- 字段通过名称哈希匹配，若未找到或哈希冲突会报错。
- `priv_access!` 只读，字段类型必须实现 `Copy`；写操作请使用指针形式并在 `unsafe` 中完成。
- 宏必须在启用 wrapper 的编译流程中使用，否则占位函数会 panic 提示。

## 集成测试（示例工程）
仓库自带 fixtures 工作区，可验证功能：
```bash
# 在仓库根目录
cargo test -p priv_access_driver -- --nocapture
```
测试会自动构建 wrapper，并以 `RUSTC_WRAPPER` 运行 `tests/fixtures/priv_access_example` 的用例。

## 常见问题
- **构建失败：找不到 nightly** → 安装/切换到 nightly，或确认 `rust-toolchain.toml` 对应版本已安装。
- **占位函数 panic** → 确认已设置 `RUSTC_WRAPPER` 指向构建好的 `priv_access_driver`。
- **字段非 Copy 报错** → 仅 `priv_field_ptr!` 可用于可变访问；直接读需字段实现 `Copy`。
