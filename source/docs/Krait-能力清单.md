# Krait 能力清单（对齐 Penumbra 能力面）

这份清单回答一个问题：**Penumbra 能做的事，Krait 现在能做到哪一步**。每行都要有可复核的证据（命令或文件）；做不到的写清缺什么、为什么，不留"基本可用"。

复核方式：`cargo build` 后按"证据"列的命令逐条跑；整表回归是 `pwsh -NoProfile -File dev\run_all.ps1`（12 关）。

## 1. 语言面

| 能力 | Penumbra | Krait | 证据 | 缺项 / 说明 |
| --- | --- | --- | --- | --- |
| 标量类型 | int8..uint64 / float / decimal / bool / char / string / WStr / Bytes | int8..uint32 / int / uint / float / float32 / decimal / bool / char / str / bytes | `dev\spec\run\t_convert.krt` | Krait 无 64 位宽整数的独立名，`int` 即 64 位 |
| 类 / 结构体 | `class` / `struct` | `kind`（含 `static kind`） | `dev\spec\run\t_generics.krt` 与 `t_struct_val.krt` | 命名不同，语义对齐 |
| 枚举 | `enum` | `enum`（编译期常量） | `dev\spec\run\t_enum.krt` | — |
| 联合 | 有 | 有（`A \| B`） | `dev\spec\run\t_union.krt` | — |
| 接口 / 抽象 | 有 | `interface` / `abstract` | `dev\spec\run\t_generics.krt` 的抽象/接口段 | — |
| 泛型类型 | 有 | `kind Box<T>`，运行期擦除 | `dev\spec\run\t_generics.krt` | **泛型函数不开放**（报 K-S101），需要时用具体类型重载 |
| 闭包 / 委托 | 有 | `delegate<...>` + lambda | `dev\spec\run\t_lambda.krt` | — |
| 异常 | try/catch/finally | try/catch/finally + 重抛 | `dev\spec\run\t_rethrow.krt` | — |
| 模式匹配 | `match` | `match`（含区间、覆盖判定） | `dev\spec\run\t_match.krt` | — |
| 可空与收窄 | 有 | `T?` + 流敏感收窄 | `dev\spec\run\t_nul.krt` | — |
| 异步 | `async`/`await`/`spawn` | `async`/`await`/`spawn`/`group`/`cancel`/`timeout` | `dev\run_async.ps1`（6 用例） | Krait 多出 `group`；Penumbra 的取消靠 Task 句柄 |
| 线程池 | 运行期作业队列 | `kc run --async-threads N` | `dev\run_async.ps1` | 跨线程只搬可复制值，对象/闭包/任务/句柄跨线程报 K-A010 |

## 2. 内存管理

| 能力 | Penumbra | Krait | 证据 |
| --- | --- | --- | --- |
| 默认回收 | VERDICT（编译器插桩）+ CORONA 托管 | ARC-GC（引用计数 + 环回收） | `dev\run_gc.ps1`（5 条）、`--gc-trace` |
| 手动释放 | 禁（`PN-M906`） | 禁（`K-B020` 只管关闭句柄；`Free` 类调用走 `ffi::is_manual_release`） | `krait\src\ffi.rs` |
| 句柄 | `handle<T>` 自动关闭 | `Handle<T>`，出作用域关闭 | `dev\spec\run\t_deinit_handle.krt` |
| 外部托管对象 | 纯 GC，手动释放报 M-906 | 同（ARC 计数，Free 不生效） | 见 §5 第 3 条 |

## 3. 跨语言

| 能力 | Penumbra | Krait | 证据 |
| --- | --- | --- | --- |
| 外部函数声明 | `import f from 别名 (参数: 类型) -> R { … }` | `import f from 别名 (类型 参数) returns R;` | `dev\spec\run\t_dll_import.krt` |
| DLL 路径别名 | `type X = dll "user32.dll";` | `type X = dll "user32.dll";` | 同上 |
| 传统 extern 块 | 不提供 | `extern "stdcall" space user32 { def … }` | `dev\spec\run\t_struct_val.krt` |
| 结构体按值传 / sret | 有 | 有（`assert sizeof` + 8/16 字节分槽） | `dev\spec\run\t_struct_val.krt` |
| 回调 | `delegate` + thunk | `delegate` + thunk | `dev\spec\run\t_ffi3.krt` |
| 包成 Windows DLL | `pnb cabi` | `kc cabi` | `dev\run_tools.ps1`、`cabi` 关 |
| 路径规则 | 裸名走系统搜索；最多一层 `..`；绝对路径报 R-104 | 同（`K-R103`/`K-R104`） | `dev\spec\neg\k_r103_up_dll.krt`、`k_r104_abs_dll.krt` |
| 别名点函数 | 报 `PN-R110` | 报 `K-R110` | `dev\spec\neg\k_r110_alias_dot.krt` |
| 未声明别名 | 报 `PN-R105` | 报 `K-R105` | `dev\spec\neg\k_r105_unknown_alias.krt` |

**已知缺项（写清，不假装）**

1. **`unsafe { }` / `Ptr<T>` 在 Krait 前端还没有关键字**。`own` / `borrow` 形参前缀已有：`own` 参与所有权检查（缺 `move` 报 `K-L303`，见下条），`borrow` 是默认借用的显式写法；`unsafe` 块与 `Ptr<T>` 语义（Penumbra 的 P-4xx 段）尚未接进 Krait 解析器与语义检查。
2. **`move` 已成对（2026-12-13）**：`move x` / `move a.b` 能解析、能编，运行期零成本；移交之后旧名字再读报 `K-L301`，二次移交报 `K-L301`，非变量操作数报 `K-L302`（`dev\spec\neg\k_l301_moved.krt`、`dev\spec\pos\move_ok.krt`）。反向也被管住了：形参写 `own` 表示"这个位置接管所有权"，实参是变量名或字段却没写 `move` 时报 `K-L303`；反过来把 `move` 递给不接管所有权的参数，旧名字白白作废而接收方仍在共享，报提示 `K-L304`（`dev\spec\neg\k_l303_own_missing.krt`、`dev\spec\neg\k_l304_extra_move.krt`、`dev\spec\pos\own_ok.krt`）。`new` 出来的临时值本来只有一份，不要求 `move`。这条规则存在的理由不是防悬垂（ARC 已经管住了），而是防"本该独占的状态被两处同时改"。
3. **`Clone` 关键字**未接：Krait 里复制引用类型就是赋值（ARC 语义），没有 Penumbra 那种"必须显式 Clone"的规则。
4. **模块级 `import 模块`**（引本地 `.py` 或 Krait 模块）未接：当前多文件靠 `krait.toml` 的 deps 与同目录编译单元，`import helper` 这种写法还没实现。
5. **CPython 扩展桥（P37 T3）**只有前缀识别（`pyobject_free`/`pyobject_del`），真 C API 桥未做。

## 4. 工具链

| 子命令 | 状态 | 证据 |
| --- | --- | --- |
| `kc check` | 有 | `dev\run_spec.ps1` |
| `kc build` | 有（产 UMBX） | `dev\run_tools.ps1` |
| `kc run` | 有（`--gc-trace` / `--break` / `--step` / `--debug` / `--async-threads`） | 同上 |
| `kc disasm` | 有 | `dev\run_matrix.ps1` §21 |
| `kc test` | 有 | `dev\run_tools.ps1` |
| `kc fmt` | 有（幂等有门禁） | `dev\run_all.ps1` 的 fmt 关 |
| `kc doc` / `kc pkg` / `kc cbyte` / `kc index` | 有 | `dev\run_tools.ps1` |
| `kc cabi` | 有 | `dev\run_all.ps1` 的 cabi 关 |
| `molt`（Python → Krait） | 有 | `dev\molt\`、`dev\run_tools.ps1` |

## 5. Python 生态

| 能力 | 状态 | 证据 |
| --- | --- | --- |
| 存量 `.py` 直接 check/build/run | 有（Ecdysis 迁移层） | `dev\tests\py_entry.ps1` |
| 迁移产物带 `// ECDYSIS-MIGRATED` 才放行动态语义 | 有 | `src\sema.rs` 的 `ecdysis` 门禁 |
| Python C 扩展（CPython ABI） | **无**（见缺项 5） | — |
| numpy 这类"C 里 malloc、VM 只见 PyObject" | 设计上按纯 GC 处理：缓冲由库自己 malloc，VM 只做引用计数，不调 Free，因此不会 UAF/泄漏双杀 | 说明见 `docs\Krait-外部库.md` §4 |

## 6. 诊断码

Krait 与 Penumbra 共用同一段规则、同一套码号语义，只有前缀不同（`PN-` / `K-`）。Krait 侧独有的两条是本次新增的 `K-R110`（别名不含函数）与 `K-R105`（别名未声明）；`K-R103`/`K-R104` 与 Penumbra 的 `PN-R103`/`PN-R104` 一一对应。码表登记在 `src\diag.rs` 的 `CODES`，`lookup()` 对未登记码直接 panic，所以新增码必须同批登记。
