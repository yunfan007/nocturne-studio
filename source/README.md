# Nocturne Studio

**一套从编译器一直写到窗口标题栏的 Windows 开发工作台。**
没有 Electron，没有 .NET 运行时，没有 Python 解释器垫底——编译器、IDE、文件管理器全是原生 x64 程序，装完就能跑。

[![Release](https://img.shields.io/badge/release-1.1.2-4f7cff)](releases)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-2b2b2b)](releases)
[![License](https://img.shields.io/badge/license-DOCA%201.0-8a6cff)](LICENSE.md)

---

## 这是什么

Nocturne Studio 不是"又一个编辑器"。它把四件通常分散在不同项目里的事，做进了同一套工具链：

| 组件 | 一句话 | 你会注意到的地方 |
|---|---|---|
| **Penumbra** | 面向系统层的静态语言，显式所有权 + 双内存回收 | `move` 是硬规则，漏写编译不过；`Clone` 才复制 |
| **Krait** | 读起来像 Python、跑起来是字节码的语言 | 缩进或花括号都认，`async` 直接写在签名里 |
| **Antumbra IDE** | 给这两门语言用的原生 IDE | 启动是即时渲染的，不是先放一段视频 |
| **Facula** | 带快照的文件管理器 | 改坏了能回到上一个快照，不靠云同步 |

整套东西共用一条工具链：`pnb` 编译 Penumbra，`kc` 编译 Krait，IDE 两个都认，安装包一个 exe。

---

## 三十秒看语言

**Penumbra** —— 所有权写在语法里，不靠注释约定：

```penumbra
namespace demo.hello;

using System.Console as con;

int32 Main() {
    con.WriteLine(`hello, penumbra`);
    return 0;
}
```

**Krait** —— 熟悉的味道，但类型是认真的：

```krait
space demo {
    def main() returns void {
        Io.write_all("hello, krait\n");
    }
}
```

两门语言都能直接编到原生 x64 汇编（Penumbra 的 `--backend native`），也能跑在自带的字节码 VM 上。同一条语义，两条落地路径。

---

## 为什么值得一看

- **编译器是自举式的工程练习，不是玩具**。词法、语法、语义、借用/所有权检查、字节码、JIT 之外的 x64 汇编后端、C ABI 导出、链接期强持有边分析，全部在一个 Rust 工作区里。
- **内存模型是显式的**。Penumbra 有两套回收：VERDICT（按簇判定的引用计数 + 环处理）与 ARC-GC；Krait 统一走 VERDICT。你能在文档里读到判定规则，而不是"相信 GC"。
- **没有隐藏的宿主**。IDE 用 Win32 + 自绘，文件管理器用同一套原生控件；不下载 Chromium，不要求管理员装 runtime。
- **错误码是产品的一部分**。每条诊断都有编号、触发条件、两条改法，`pnb doc codes` / `kc doc codes` 可以直接查。

---

## 安装

到 [Releases](releases) 下载 `NocturneStudio-1.1.2-Setup.exe`，双击安装。安装器是单文件、无依赖的，装完在开始菜单里能找到 IDE、编译器与 Facula。

想先看文档：`Penumbra-Tutorial-1.1.2.pdf` 与语言规范一起放在发行版附件里。

---

## 从源码构建

需要 **Rust stable** 与 **Visual Studio 2022 Build Tools（含 MSVC x64 与 ml64）**——原生汇编后端要调 `ml64`。

标准做法是**一次全编**，不要逐个组件手工 `cargo build`：

```powershell
pwsh -File build.ps1 -All
```

这一条命令会编译全部组件、打出单文件安装包、按安装后的真实布局整理出 `构建\Studio`，自检组件位置与运行链，最后删掉 `target`、`stage`、`bin` 等中间目录。

产物只有两处：

- `构建\Studio\` —— 完整的一套，`bin\` 下 `pnb.exe`、`antumbra.exe`、`facula.exe`、`kc.exe`、`molt.exe`、`pnb_runtime.dll` 齐全且同级，`docs\`、`examples\` 就位，可直接运行，也可整目录拷走
- `构建\发行\NocturneStudio-1.1.2-Setup.exe` —— 单文件安装包

单独编译某个组件只用于调试：它只更新 `构建\bin`，不整理 Studio，也不清中间目录，产物不算完整交付。

```powershell
pwsh -File build.ps1 -Components pnb,krait   # 调试用
pwsh -File build.ps1 -List                   # 看组件与产物
```

不带参数运行会打开键盘选择界面；推荐 `A` 全选后回车，走标准全编流程。

书稿用 XeLaTeX 两遍编译：

```powershell
cd books\penumbra-tutorial
xelatex -interaction=nonstopmode main.tex
xelatex -interaction=nonstopmode main.tex
```

---

## 仓库结构

```
source/                 程序源码与文档源码
  src/                  Penumbra 编译器、IDE、LSP、原生后端
  krait/                Krait 编译器与 VM
  apps/facula/          Facula 文件管理器
  installer/            单文件安装器
  proj/                 Win32 / COM 投影声明（.pnbi）
  docs/                 语言规范、语法参考、BCL、ABI、诊断码
  books/penumbra-tutorial/  教程书稿（LaTeX）
  assets/               图标与启动画面

artifacts/              只放最新一版编译产物
  NocturneStudio-1.1.2-Setup.exe
  Penumbra-Tutorial-1.1.2.pdf
```

测试用例、开发台账与内部审核记录不随仓库发布——这里只留能读、能编、能改的东西。

---

## 文档地图

| 想了解 | 打开 |
|---|---|
| 语言全貌 | `source/docs/Penumbra-语言规范-v1.0.pdf` |
| 语法速查 | `source/docs/语法参考.md` |
| 标准库 | `source/docs/BCL参考.md` |
| 编译器内部 | `source/docs/参考实现详解.md`、`docs/reference/字节码与VM.md` |
| 原生 ABI | `source/docs/reference/原生ABI.md` |
| 诊断码 | `source/docs/reference/诊断码.md` |
| 教程 | `source/books/penumbra-tutorial/` |
| Krait | `source/docs/Krait-语言规范-v0.1-预览.pdf`、`Krait-外部库.md` |

---

## 当前边界

- 只支持 Windows x64；原生后端依赖 MSVC 工具链。
- 原生后端是子集：没有隐式析构；句柄类 `Clone` 与字节码后端同语义，复制一份持有权，不做共享引用。
- Krait 的 `Clone` 关键字尚未实现；是否需要独占由形参前缀 `own` 在编译期管住。
- 教程目前只覆盖 Penumbra；Krait 教程在写。

这些边界写在文档里，也写在编译器的报错里——不会用"看起来能跑"糊过去。

---

## 许可

授权条款见 [LICENSE.md](LICENSE.md)（Dfrisc Open Content Agreement 1.0）。使用前请读一遍：它不是 MIT，也不是 Apache。

