// Nocturne Studio 单文件安装器。
//
// 一个 exe 干四件事：图形化安装、命令行静默安装、把自己当打包器用、卸载。
// 载荷格式见 `payload.rs`：stub 贴在安装包开头，载荷贴在尾部。
//
// 安装包带 requireAdministrator 清单（见 build.rs），所以正常双击就会提权；
// 提权后按“整机安装”的口径走：%ProgramFiles%\NocturneStudio、HKLM 卸载项、
// 公共开始菜单与公共桌面、系统 PATH。没有管理员权限时自动退回按用户安装。
//
// 命令行：
//   NocturneStudio-1.1.2-Setup.exe                       图形界面（双击就是这条路）
//   NocturneStudio-1.1.2-Setup.exe --silent              静默安装到默认目录
//   NocturneStudio-1.1.2-Setup.exe --dir=<路径>           指定安装目录
//   NocturneStudio-1.1.2-Setup.exe --no-path             不改 PATH
//   NocturneStudio-1.1.2-Setup.exe --no-shortcuts        不建快捷方式
//   NocturneStudio-1.1.2-Setup.exe --uninstall           卸载
//   NocturneStudio-1.1.2-Setup.exe --pack <目录> <输出.exe>   重新打包（需已提权）
//   NocturneStudio-1.1.2-Setup.exe --version
//
// 关于输出：这个 exe 是 GUI 子系统，控制台里 `println!` 在管道下写不进去，
// 所以命令行模式一律走 stderr（`emit`）——cmd / PowerShell 都收得到。
// 构建脚本用的是同目录的 nocturne-pack.exe（控制台子系统），它才吃 stdout。

#![windows_subsystem = "windows"]

mod gui;
mod payload;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

pub const VERSION: &str = "1.1.2";
/// 显示名（开始菜单、应用列表里看到的）。
pub const PRODUCT: &str = "Nocturne Studio";
/// 目录名（不带空格，安装路径与注册表键都用它）。
pub const DIR_NAME: &str = "NocturneStudio";

const HELP: &str = "\
Nocturne Studio 安装程序

  不带参数运行            打开图形界面安装
  --silent, /S           静默安装（不弹窗）
  --dir=<路径>, /D=<路径>  指定安装目录
  --no-path              不把 bin 加入 PATH
  --no-shortcuts         不创建快捷方式
  --uninstall            卸载
  --pack <目录> <输出>     重新打包（需要管理员权限）
  --version, /V          打印版本后退出
  --help                 显示这段说明
";

// ---------------------------------------------------------------- 进度回调

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// 扫描载荷（算进度条分母）
    Scan,
    /// 释放文件
    Extract,
    /// 注册快捷方式 / PATH / 卸载项
    Configure,
    Done,
}

/// 安装过程的观察者。图形界面把事件翻译成进度条，命令行只印几行。
pub trait Sink: Send {
    fn stage(&self, stage: Stage);
    fn totals(&self, files: usize, bytes: u64);
    fn file(&self, name: &str, files_done: usize, bytes_done: u64);
    fn log(&self, msg: String);
}

/// 命令行模式的观察者：`quiet` 为真时只留错误。
struct SilentSink {
    quiet: bool,
}

impl Sink for SilentSink {
    fn stage(&self, stage: Stage) {
        if self.quiet {
            return;
        }
        match stage {
            Stage::Scan => emit("正在扫描安装包…"),
            Stage::Extract => emit("正在释放文件…"),
            Stage::Configure => emit("正在注册快捷方式与卸载项…"),
            Stage::Done => emit("完成。"),
        }
    }
    fn totals(&self, files: usize, _bytes: u64) {
        if !self.quiet {
            emit(&format!("载荷共 {files} 个文件"));
        }
    }
    fn file(&self, _name: &str, files_done: usize, _bytes_done: u64) {
        if !self.quiet && files_done % 40 == 0 {
            eprint!(".");
        }
    }
    fn log(&self, msg: String) {
        if !self.quiet {
            emit(&msg);
        }
    }
}

/// 命令行输出统一走 stderr：GUI 子系统进程的 stdout 在管道下不可写。
fn emit(msg: &str) {
    eprintln!("{msg}");
}

// ---------------------------------------------------------------- 路径与权限

pub fn program_files() -> PathBuf {
    env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
}

pub fn local_app_data() -> PathBuf {
    env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"))
}

/// 旧版（1.1.1 及以前）按用户安装的位置。新版以整机安装为主，这里只用于“迁移旧装”。
pub fn legacy_dir() -> PathBuf {
    local_app_data().join("Programs").join(DIR_NAME)
}

pub fn default_dir(elevated: bool) -> PathBuf {
    if elevated {
        program_files().join(DIR_NAME)
    } else {
        legacy_dir()
    }
}

/// 判权限：在 Program Files 里建一个空文件再删掉。比查令牌简单，也不会留下痕迹。
pub fn is_elevated() -> bool {
    let probe = program_files().join(".nocturne-elevation-probe");
    match fs::File::create(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn powershell() -> PathBuf {
    let sys = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let ps = sys.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if ps.is_file() {
        ps
    } else {
        PathBuf::from("powershell.exe")
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    /// CREATE_NO_WINDOW
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

// ---------------------------------------------------------------- 安装

#[derive(Clone, Debug)]
pub struct Choices {
    pub dir: PathBuf,
    pub shortcuts: bool,
    pub path_entry: bool,
    /// 安装完成后要清掉的旧目录（用户在界面上勾了才会给）。
    pub clean_legacy: Option<PathBuf>,
    /// 装完是否顺便拉起 IDE（只有图形界面用得到）。
    pub launch: bool,
}

impl Choices {
    pub fn new(elevated: bool) -> Self {
        Choices {
            dir: default_dir(elevated),
            shortcuts: true,
            path_entry: true,
            clean_legacy: None,
            launch: true,
        }
    }
}

/// 释放载荷 → 后置配置。`dir` 里会多出 post-install.ps1、uninstall.ps1 等脚本。
pub fn install(exe: &Path, choices: &Choices, sink: &dyn Sink) -> Result<(), String> {
    sink.stage(Stage::Scan);
    let (entries, total_bytes) = payload::scan(exe)?;
    sink.totals(entries.len(), total_bytes);

    if let Some(parent) = choices.dir.parent() {
        if !parent.exists() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建 {} 失败：{e}", parent.display()))?;
        }
    }
    fs::create_dir_all(&choices.dir)
        .map_err(|e| format!("创建安装目录 {} 失败：{e}", choices.dir.display()))?;

    sink.stage(Stage::Extract);
    let mut files_done = 0usize;
    payload::extract(exe, &entries, &choices.dir, |name, bytes| {
        files_done += 1;
        sink.file(name, files_done, bytes);
    })?;
    sink.log(format!(
        "已释放 {} 个文件到 {}",
        entries.len(),
        choices.dir.display()
    ));

    if let Some(old) = &choices.clean_legacy {
        if old != &choices.dir && old.exists() {
            sink.log(format!("清理旧安装：{}", old.display()));
            if let Err(e) = remove_dir_all_robust(old) {
                sink.log(format!("旧安装没清干净（不影响新装）：{e}"));
            }
        }
    }

    sink.stage(Stage::Configure);
    let script = choices.dir.join("post-install.ps1");
    if script.is_file() {
        let mut cmd = Command::new(powershell());
        cmd.arg("-NoProfile")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-File")
            .arg(&script)
            .arg("-InstallDir")
            .arg(&choices.dir)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if is_elevated() {
            cmd.arg("-AllUsers");
        }
        if !choices.shortcuts {
            cmd.arg("-NoShortcuts");
        }
        if !choices.path_entry {
            cmd.arg("-NoPath");
        }
        hide_console(&mut cmd);
        let status = cmd
            .status()
            .map_err(|e| format!("调用 PowerShell 失败：{e}"))?;
        if !status.success() {
            return Err(format!("后置配置失败（退出码 {:?}）", status.code()));
        }
        sink.log("已注册快捷方式、PATH 与卸载项".into());
    } else {
        sink.log("载荷里没有 post-install.ps1，跳过快捷方式与卸载项注册".into());
    }

    sink.stage(Stage::Done);
    Ok(())
}

fn remove_dir_all_robust(dir: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) => {
            // 目录里有正在运行的 exe 时删不掉，让 cmd 再试一次
            let _ = Command::new("cmd")
                .args(["/c", "rd", "/s", "/q"])
                .arg(dir)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if dir.exists() { Err(e) } else { Ok(()) }
        }
    }
}

// ---------------------------------------------------------------- 卸载 / 打包

fn resolve_installed_dir(hint: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(d) = hint {
        if d.join("uninstall.ps1").is_file() {
            return Some(d);
        }
    }
    for cand in [default_dir(true), default_dir(false), legacy_dir()] {
        if cand.join("uninstall.ps1").is_file() {
            return Some(cand);
        }
    }
    None
}

fn uninstall(hint: Option<PathBuf>) -> Result<(), String> {
    let dir = resolve_installed_dir(hint)
        .ok_or_else(|| "找不到已安装的 Nocturne Studio（没有 uninstall.ps1）".to_string())?;
    let script = dir.join("uninstall.ps1");
    emit(&format!("卸载：{}", dir.display()));
    let mut cmd = Command::new(powershell());
    cmd.arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(&script)
        .arg("-InstallDir")
        .arg(&dir);
    if is_elevated() {
        cmd.arg("-AllUsers");
    }
    let status = cmd
        .status()
        .map_err(|e| format!("调用 PowerShell 失败：{e}"))?;
    if !status.success() {
        return Err("卸载脚本返回失败".into());
    }
    Ok(())
}

fn pack_self(src: &Path, out: &Path) -> Result<(), String> {
    let me = env::current_exe().map_err(|e| format!("找不到自身路径：{e}"))?;
    if payload::has_payload(&me) {
        emit("提示：自身已带旧载荷，会先切掉再重新打包");
    }
    let (files, payload_bytes, total) = payload::pack(&me, src, out)?;
    emit(&format!(
        "打包完成：{}（{} 个文件，载荷 {:.1} MB，总计 {:.1} MB）",
        out.display(),
        files,
        payload_bytes as f64 / 1048576.0,
        total as f64 / 1048576.0
    ));
    Ok(())
}

// ---------------------------------------------------------------- 入口

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        return match gui::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                emit(&format!("界面启动失败：{e}"));
                ExitCode::from(1)
            }
        };
    }
    match cli(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            emit(&format!("失败：{e}"));
            ExitCode::from(1)
        }
    }
}

fn cli(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--help" || a == "-h" || a == "/?") {
        emit(HELP);
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "/V") {
        emit(&format!("{PRODUCT} Setup {VERSION}（图形界面安装程序）"));
        return Ok(());
    }
    if let Some(pos) = args.iter().position(|a| a == "--pack") {
        let src = args.get(pos + 1).ok_or("--pack 需要源目录")?;
        let out = args.get(pos + 2).ok_or("--pack 需要输出路径")?;
        return pack_self(Path::new(src), Path::new(out));
    }

    let mut dir: Option<PathBuf> = None;
    let mut silent = false;
    let mut no_path = false;
    let mut no_shortcuts = false;
    let mut uninstall_flag = false;
    for a in args {
        match a.as_str() {
            "--silent" | "/S" => silent = true,
            "--no-path" => no_path = true,
            "--no-shortcuts" => no_shortcuts = true,
            "--uninstall" => uninstall_flag = true,
            s if s.starts_with("--dir=") => dir = Some(PathBuf::from(&s[6..])),
            s if s.starts_with("/D=") => dir = Some(PathBuf::from(&s[3..])),
            s => return Err(format!("不认识的参数：{s}")),
        }
    }

    if uninstall_flag {
        return uninstall(dir);
    }

    let elevated = is_elevated();
    let mut choices = Choices::new(elevated);
    if let Some(d) = dir {
        choices.dir = d;
    }
    choices.path_entry = !no_path;
    choices.shortcuts = !no_shortcuts;
    choices.launch = false;
    if choices.dir == legacy_dir() && elevated {
        // 显式指定了旧位置，就别再清它自己
        choices.clean_legacy = None;
    }
    if !silent {
        emit(&format!("{PRODUCT} {VERSION}（静默模式）"));
        emit(&format!("安装位置：{}", choices.dir.display()));
    }
    let exe = env::current_exe().map_err(|e| format!("找不到自身路径：{e}"))?;
    install(&exe, &choices, &SilentSink { quiet: silent })?;
    if !silent {
        emit(&format!("已安装到：{}", choices.dir.display()));
        emit("  命令行：pnb --help");
        emit(&format!("  IDE   ：开始菜单 → {PRODUCT}"));
    }
    Ok(())
}

