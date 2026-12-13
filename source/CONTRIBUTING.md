# 参与开发

这个仓库是两个人的活：一个人（我）负责设计与验收，AI 负责实现。所以下面的规矩不是"开源社区礼仪"，而是**让下一个人接手时不用重新猜一遍**。

## 1. 目录先认清

```
源码\           Penumbra 编译器 / 运行时 / IDE（Rust，包名 pnb）
源码\krait\     Krait 语言、VM、molt 迁移层（Rust，bins: kc / molt）
测试程序\       用本语言写的实际程序（Coffer 密匣等），既是样例也是验收对象
proj\           投影库（.pnbi），编进二进制，改完要重编
docs\           规格、已知问题、审核报告
plan.json       任务状态机（do / done_when / rollback / status / evidence）
```

## 2. 动手前先看三份东西

1. `源码\docs\全量审核报告.md` —— 现在有哪些已知缺口、哪些是"明示不支持"。
2. `源码\docs\已知问题.md` —— 明确不修的东西（环核自环、协作式超时边界、反射不碰实例字段…）。
3. `plan.json` —— 想改的东西落在哪一步；`status` 不是 `done` 的，先读 `evidence` 看卡在哪。

## 3. 提交要求

- **每条改动都要有能让别人复跑的证据**：命令 + 期望输出，写进 `plan.json` 的 `evidence` 或 commit message。
- **不许把"没实现"写成"已支持"**：不支持就在错误信息里说清"哪一段不支持、替代路径是什么"（例如原生汇编后端的 `Clone` 直接报错，而不是悄悄给共享引用）。
- **诊断码必须登记**：新增 `PN-*` 码要同步 `src\diag_catalog.rs`，否则 `dev\tests\check_diag_catalog.ps1` 会红（它扫源码字面量与目录是否一一对应）。
- **改 `proj\*.pnbi` 后必须登记进 `src\builtin.rs` 的 `PROJ_SOURCES`**（`include_str!`），否则运行时报"找不到模块"。
- **改字节码格式要带版本号**：`src\format.rs` 的 `FORMAT_VERSION` 加一，并在读取侧保留旧版本分支。

## 4. 本地门禁（提交前跑一遍）

```powershell
cd 源码
cargo test                                  # lib 44 / antumbra 126 / 其它 72
cargo clippy --bins --lib                   # 只允许纯风格告警
pwsh -NoProfile -File dev\tests\run_examples.ps1
pwsh -NoProfile -File dev\tests\run_lsp.ps1
pwsh -NoProfile -File dev\tests\check_diag_catalog.ps1
pwsh -NoProfile -File dev\tests\test_async.ps1
pwsh -NoProfile -File dev\tests\test_reflect.ps1
pwsh -NoProfile -File dev\tests\test_single_instance.ps1
pwsh -NoProfile -File dev\tools\audit_panics.ps1 -Root src     # 生产段 unwrap 数不许无故上涨
```

界面改动额外跑（需要窗口）：

```powershell
pwsh -NoProfile -File dev\tools\screenshot_baseline.ps1 -Name main -Launch
```

Krait 侧：

```powershell
cd 源码\krait
cargo build --bin kc --bin molt
pwsh -NoProfile -File dev\tests\py_host.ps1       # 没有 python3.dll 会自动跳过
```

## 5. 风格约定（本仓特有，不是通用审美）

- 注释解释**为什么**，不复述代码；尤其要写"不这么做会怎样"。
- 报错信息给人看：说清发生了什么、怎么绕开；不写"internal error"。
- 宁可显式报错，也不要静默降级（例如 `Clone` 未实现就报错，不假装成功）。
- 代码里不放 `TODO` 占位。做不完的写进 `docs\已知问题.md` 并说明卡点，这样它不会变成幽灵。
