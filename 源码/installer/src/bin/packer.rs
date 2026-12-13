// 打包器：把已就绪的安装目录贴到 stub 尾部，产出单文件安装包。
//
//
// 为什么单独一个 exe：setup.exe 带 requireAdministrator 清单，未提权的构建脚本
// 拉起它会被 UAC 拦下（CreateProcess 直接返回 740）。打包这一步不需要管理员权限，
// 所以让它走一个不带清单的控制台小程序，构建流程就能全程无人值守。
//
// 用法：
//   nocturne-pack --stub <nocturne-setup.exe> --src <安装目录> --out <输出.exe>
//   nocturne-pack <stub> <src> <out>            （位置参数写法）

#[allow(dead_code)]
#[path = "../payload.rs"]
mod payload;

use std::path::PathBuf;

const VERSION: &str = "1.1.2";

fn main() {
    if let Err(e) = run() {
        println!("打包失败：{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("nocturne-pack {VERSION}");
        return Ok(());
    }

    let mut stub: Option<PathBuf> = None;
    let mut src: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;

    let mut i = 0;
    let mut positional: Vec<String> = Vec::new();
    while i < args.len() {
        match args[i].as_str() {
            "--stub" => {
                stub = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--src" | "--from" => {
                src = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--out" | "--to" => {
                out = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }
    if positional.len() >= 3 {
        stub = Some(PathBuf::from(&positional[0]));
        src = Some(PathBuf::from(&positional[1]));
        out = Some(PathBuf::from(&positional[2]));
    }

    let stub = stub.ok_or("缺少 --stub（要贴载荷的可执行文件）")?;
    let src = src.ok_or("缺少 --src（安装目录）")?;
    let out = out.ok_or("缺少 --out（输出路径）")?;
    if !stub.is_file() {
        return Err(format!("stub 不存在：{}", stub.display()));
    }
    if payload::has_payload(&stub) {
        println!(
            "提示：{} 自带旧载荷，已先切掉再重新打包",
            stub.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
        );
    }

    let (files, plen, total) = payload::pack(&stub, &src, &out)?;
    println!(
        "打包完成：{}（{} 个文件，载荷 {:.1} MB，总计 {:.1} MB）",
        out.display(),
        files,
        plen as f64 / 1048576.0,
        total as f64 / 1048576.0
    );
    Ok(())
}

