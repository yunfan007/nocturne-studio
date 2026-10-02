# Krait 调外部库：DLL、Win32、Python 兼容层

这篇只讲一件事：**怎么让 Krait 用上别人的库，以及用到什么程度是安全的**。写法与 Penumbra 是同一套机制，区别只在表面语法（Krait 是 `类型 名字`，块用花括号但不作语法依据）。

## 1. DLL：路径是别名，函数逐个 import

```krait
module T.Dll;

// ① 别名只承载地址，不含任何函数
type User32 = dll "user32.dll";

// ② 函数逐个引入：类型在前、名字在后，和 def 一致
import GetSystemMetrics from User32 (int32 index) returns int32;

space T.Dll {
    def main() returns void {
        // ③ 直接按名字调用，不写 User32.
        print(GetSystemMetrics(0));
    }
}
```

`kc run` 这条的输出是屏幕宽度；仓库里的 `dev\spec\run\t_dll_import.krt` 就是它，`dev\run_spec.ps1` 每次都会跑。

**为什么不把函数塞进别名里**：一枚 DLL 动辄上千个导出，塞进类型体等于"引入即污染命名空间"，也没法只导你想用的那几个。别名只回答"地址在哪"，函数靠 `import … from` 逐个引入，导入面始终可见。

**路径规则（与 Penumbra 的 `type X = lib` 同源）**

| 写法 | 结果 |
| --- | --- |
| `"user32.dll"` | 系统搜索（System32、PATH） |
| `"./native/mylib.dll"` | 相对项目目录 |
| `"../shared/x.dll"` | 上一层，最多一层 |
| `"../../x.dll"` | 报 `K-R103` |
| `"C:/Windows/System32/user32.dll"`、UNC | 报 `K-R104` |

绝对路径写死就只能在你这台机器上编译，所以直接拒绝。换目录、升版本只改这一行。

**四条诊断码**

| 码 | 什么时候 |
| --- | --- |
| `K-R103` | 路径向上超过项目目录 |
| `K-R104` | 绝对路径或 UNC |
| `K-R105` | `import f from 别名` 里的别名没声明过 |
| `K-R110` | 写 `别名.函数(...)`，或把别名当值用 |

写 `User32.MessageBoxW(...)` 会得到 `K-R110`，消息里直接给出该写的那一行 `import`。

## 2. 传统 `extern` 块还能用

老写法是"把一批函数一次性放进一个 space"：

```krait
extern "stdcall" space user32 {
    def GetSystemMetrics(int32 index) returns int32;
}
```

区别只有调用处：这种要写 `user32.GetSystemMetrics(0)`，`import … from` 那种写裸名。两种都走同一张 FFI 宽度表和同一个调用路径（`ffi::call_int` / `call_float`），没有第二套实现。

## 3. 结构体按值传

```krait
kind Point { int32 x = 0; int32 y = 0; }
assert sizeof(Point) == 8;
```

`≤8` 字节占一个整数槽，`9..16` 占两个，`>16` 走隐藏指针；返回值同理（`>8` 字节走 sret）。`assert sizeof` 不是装饰：没有它，编译器不知道怎么分槽，跨边界就会传错。`dev\spec\run\t_struct_val.krt` 用探针 DLL 验了这四条。

## 4. Python 生态：能保证什么、不能保证什么

### 4.1 存量 `.py` 直接编到 VM

`kc check/build/run 某个.py` 会先过 Ecdysis 迁移层（`molt_core`），产物首行带 `// ECDYSIS-MIGRATED`。只有带这个标记的迁移产物才放行动态语义（算术/复合赋值/变量赋值），手写代码不受影响——这样"迁移过来的宽松写法"和"新写的严格写法"不会互相污染。

### 4.2 Python C 扩展（CPython ABI）

**当前没有实现**。原因不是难写，而是两个结构性问题：

1. **CPython 的 C API 绑死在 CPython 虚拟机上**：`PyObject` 的引用计数、`GIL`、`PyTypeObject` 的函数指针表，都需要一个活着的 CPython 解释器。Krait 不带 CPython，就没有这些结构的实例。
2. **numpy 这类库不是源码**：它编译成 `.pyd`/`.so`，Krait 无法把它"编译到 VM 里"，只能当二进制库调。

所以现阶段的边界是：**Krait 只能保证"调用这一层"不出错**（参数宽度、字符串编码、结构体布局、返回值解释），C 库内部的越界、UAF、泄漏不在我们的保证范围内——那部分代码不由我们生成，也不由我们执行。要做真桥接，得先决定"嵌入一个 CPython 运行时"还是"重写 ABI 层"，两条路都不是加个 import 能解决的，因此在清单里明确记为缺项，而不是假装支持。

### 4.3 那么 numpy 的缓冲区怎么办

numpy 的数组缓冲是它自己 `malloc` 的，Krait 拿到的只是一个包着指针、形状、步长的 `PyObject`。真要接，做法只能是：

- **缓冲归库管**：`malloc`/`free` 都在库内部，Krait 只做引用计数（`Py_INCREF`/`Py_DECREF` 等价物），**绝不调 `Free`**；
- **VM 侧按纯 GC 处理**：对象存活期由引用计数决定，回收时机由运行时决定，不给用户"手动释放"的入口（手动释放一律报错，与 `M-906` 同义）；
- 这样做的收益是**不会出现双重释放与 UAF**；代价是"库内部自己的 bug 我们兜不住"——这一点必须写在文档里，而不是靠宣传语掩盖。

## 5. 把 Krait 程序包成 DLL 给 C 用

`kc cabi <文件>` 会生成 `.c`/`.h` 并把 UMBX 整图追加到 DLL 尾部，加载时从尾部取回字节码，执行仍在 `krait_runtime.dll` 里。C 侧只看到普通 `__stdcall` 导出，不需要知道 Krait 存在。见 `dev\run_tools.ps1` 的 cabi 关。

## 6. 现在还不能做的（诚实清单）

1. `unsafe { }` 与 `Ptr<T>`：Krait 前端还没有这两个关键字，只能用 `own`/`borrow` 与现有 FFI 宽度表。
2. `move`：**已接**（2026-12-13）。`move x` 移交后旧名字再读报 `K-L301`，二次移交同样报 `K-L301`；运行期零成本。仍未接的是"该 move 却没 move"的反向检查——Krait 句柄靠 ARC，漏写只是多一次计数，不悬垂。
3. `Clone` 关键字：Krait 里复制引用类型就是赋值。
4. 模块级 `import 模块`（引本地 `.py` 或 Krait 模块）：还没接，目前多文件靠 `krait.toml` 的 deps。
5. 真 CPython ABI 桥：见 §4.2。

这五条都在 `docs\Krait-能力清单.md` 的缺项表里，改动其中任何一条都要同时更新那两张表。
