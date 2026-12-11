# Krait 与 CPython：三轨现状与 T3 的边界

这份文档只回答一个问题：**一个存量 Python 生态（含 numpy 这类底层全是指针的库），Krait 到底怎么用、保证到哪一步、哪里不保证。**

## 1. 三条轨，分别是什么

| 轨 | 输入 | 怎么跑 | 安全立场 |
|---|---|---|---|
| **T1** | `.py` 源码 | `molt` 迁移 → `kc check/build/run <x.py>`，编译成 UMBX 在 Krait VM 里跑 | VM 托管，Krait 自己的内存规则全生效 |
| **T2** | 纯 C ABI 的 `.dll/.so` | `extern "c" space <库名> { def … }` | 调用按签名转换；库里自己的内存不管 |
| **T3** | CPython 扩展 / 需要真 CPython 的库 | 同 T2，但库名写 `python313` 这种真运行库，调 `Py_*` | **只保证调用本身不崩**；引用计数与库内缓冲由库负责 |

T1 与 T2 已有回归；T3 本轮补上了"能真跑"的最小闭环：

```
dev\spec\run\t_py_host.krt            # 声明 python313 的 Py_Initialize / Py_GetVersion / PyRun_SimpleString / Py_FinalizeEx
krait\dev\tests\py_host.ps1           # 自动找 python3.dll，跑上面那条 spec
```

实测（Python 3.13.1，x64）输出：

```
krait-py-bridge                        ← 由 CPython 自己执行 print 打出来
Traceback (most recent call last):     ← Python 侧 raise RuntimeError('boom')
RuntimeError: boom
3.13.1 (tags/v3.13.1:0671451, …)       ← Py_GetVersion 的 cstr 返回值
py host ok                             ← Krait 侧收尾
```

也就是说：**初始化、读版本串、执行任意 Python 代码、异常路径、收尾**这五步是真的在 CPython 运行时里发生的，不是模拟。

## 2. 为什么"调用安全"能做到，而"库内部安全"做不到

`.dll` 编译出来就是机器码。要判断"这段机器码会不会越界写"，只有三条路：读它的源码（存量库没有）、做符号执行/沙箱（性能与兼容性都崩）、或者干脆不信它。

Krait 选的是第四条：**把边界划在调用点上**。

- 参数按声明的宽度转（`int32`/`int64`/`wstr`/`cstr`/`Handle`/`delegate`），不猜；
- 返回值按宽度读回（`read_wstr` / `read_cstr` 都做拷贝，绝不把库的缓冲当自己的字符串）；
- **手动释放类调用一律置空**：`Py_DECREF`、`PyObject_Free`、`free`、`CloseHandle` 这类名字，解析符号但不调用、返回 0（见 `krait\dev\spec\run\t_ffi_noop.krt`）。宁可漏收（内存/句柄晚还），不可错删（提前拆活对象 → UAF）。

代价写在明面上：**跑长命的 CPython 会涨内存**（引用计数只增不减）。这是有意的取舍，不是 bug。

## 3. numpy 这种库，具体怎么落地

numpy 的数组缓冲是它自己 `malloc` 的，Krait 拿到的只是一个包着指针/形状/步长的 `PyObject*`。两种用法：

1. **整段交给 Python**（推荐）：Krait 只负责 `Py_Initialize` + 把活交给 Python 代码（`PyRun_SimpleString` 或导入模块调函数），数组生命周期完全在 CPython 内。Krait 不碰那块缓冲，也就不存在"Krait 以为它归自己管"的问题。
2. **Krait 侧持有 `PyObject*`**：用 `Handle` 接着，**不要**在 Krait 里对它 `Py_DECREF`（那会被置空，等于不释放）；要让 CPython 自己回收，就把释放动作写回 Python 侧（`del arr`）。

第 2 条正是"纯 GC、忽略释放关键字"的落点：Krait 不参与 CPython 的引用计数，既不 UAF，也不假装自己管得了。

## 4. 做到了哪一步（2026-12-12 更新）

| 能力 | 状态 | 证据 |
|---|---|---|
| 初始化 / 版本串 / 执行 Python / 异常路径 / 收尾 | ✅ | `dev\spec\run\t_py_host.krt` |
| **标量结构化往返**：`int64` → `PyObject*` → `int64` | ✅ | `t_py_obj.krt`：造 1234567890123，读回来必须相等 |
| **对象取串**：`PyObject*` → `repr` → `utf8 bytes` → `cstr` | ✅ | 同上，Krait 直接 `print` 出 `1234567890123` |
| **显式 GIL**：`PyGILState_Ensure` / `PyGILState_Release` | ✅ | 同上，整段外面套一对 |
| 引用释放由**调用方**显式 `Py_DecRef`（GC 不代劳） | ✅ | 同上 |
| Krait record ↔ PyObject 的自动编解码 | ❌ 不做 | 要把字段布局、可变性、生命周期三件事同时定义清楚；现在用"整段写 Python"绕过 |
| 容器 / numpy 数组的零拷贝视图 | ❌ 不做 | 见第 3 节：交给 Python 侧的数组对象，Krait 只传入口出口 |
| CPython 释放 GIL 后回调进 Krait 的压测 | ❌ 未做 | `delegate` 机制 T2 已验证（`EnumWindows`），但没测"回调发生在另一个线程且 GIL 已释放" |

一句话：**标量能过去、能回来、能自己还；复合对象不做自动桥**。这条线不动，是因为自动桥一旦做半截，
出错的位置会落在 C 侧（没有诊断、没有栈），比"多写两行 Python"贵得多。

## 5. 复现命令

```powershell
cd 源码\krait
cargo build --bin kc
pwsh -NoProfile -File dev\tests\py_host.ps1        # 没有 python3.dll 的机器自动跳过（退 0）
```

脚本会连跑两条 spec：`t_py_host.krt`（能跑）与 `t_py_obj.krt`（值真的往返 + GIL）。
