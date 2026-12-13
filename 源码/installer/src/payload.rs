//! 安装包尾部的载荷读写。
//!
//! 格式（单文件安装器，不用 Inno / WiX / NSIS）：
//! ```text
//! [stub.exe][条目…][footer: u64 载荷起点][u64 载荷长度]["PNBSETUP-PAYLOAD"]
//! 条目 = u32 路径长度 + UTF-8 路径（'/' 分隔）+ u64 字节数 + 原始字节
//! ```
//! footer 固定 32 字节，贴在文件最末，所以“算出自己的载荷”不需要任何索引表。

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const MAGIC: &[u8; 16] = b"PNBSETUP-PAYLOAD";
pub const FOOTER_LEN: u64 = 32;
/// 单条路径长度上限：正常安装目录不可能有这么深的文件，超了就是载荷坏了。
const NAME_LIMIT: u32 = 4096;
const CHUNK: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub struct Entry {
    pub rel: String,
    pub size: u64,
    /// 文件数据在安装包里的绝对偏移。
    pub offset: u64,
}

/// 读 footer，返回 (载荷起点, 载荷长度)。
fn read_footer(f: &mut File, total: u64) -> Result<(u64, u64), String> {
    if total < FOOTER_LEN {
        return Err("这不是一个完整的安装包（文件太小）".into());
    }
    f.seek(SeekFrom::End(-(FOOTER_LEN as i64)))
        .map_err(|e| e.to_string())?;
    let mut footer = [0u8; 32];
    f.read_exact(&mut footer).map_err(|e| e.to_string())?;
    if &footer[16..32] != MAGIC {
        return Err("这不是一个完整的安装包（缺少载荷标记）".into());
    }
    let start = u64::from_le_bytes(footer[0..8].try_into().unwrap());
    let plen = u64::from_le_bytes(footer[8..16].try_into().unwrap());
    if start == 0 || start + plen > total {
        return Err("载荷偏移越界，安装包可能被截断".into());
    }
    Ok((start, plen))
}

/// 扫一遍目录，拿到所有条目（不读文件内容，只按长度跳过）。
///
/// 返回 (条目列表, 载荷总字节数)。安装界面要先用它把进度条的分母算出来。
pub fn scan(path: &Path) -> Result<(Vec<Entry>, u64), String> {
    let mut f = File::open(path).map_err(|e| format!("打开 {} 失败：{e}", path.display()))?;
    let total = f.metadata().map_err(|e| e.to_string())?.len();
    let (start, plen) = read_footer(&mut f, total)?;
    let end = start + plen;

    let mut entries = Vec::new();
    let mut pos = start;
    let mut bytes = 0u64;
    while pos < end {
        // 剩余空间连一个空条目头都放不下，说明载荷尾部有余数
        if end - pos < 12 {
            return Err("载荷条目区被截断".into());
        }
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut len4 = [0u8; 4];
        f.read_exact(&mut len4).map_err(|e| e.to_string())?;
        let name_len = u32::from_le_bytes(len4);
        if name_len == 0 || name_len > NAME_LIMIT {
            return Err("载荷条目路径异常".into());
        }
        let mut name = vec![0u8; name_len as usize];
        f.read_exact(&mut name).map_err(|e| e.to_string())?;
        let rel = String::from_utf8(name).map_err(|_| "载荷里的路径不是 UTF-8")?;
        let mut size8 = [0u8; 8];
        f.read_exact(&mut size8).map_err(|e| e.to_string())?;
        let size = u64::from_le_bytes(size8);

        let offset = pos + 4 + name_len as u64 + 8;
        if offset + size > end {
            return Err(format!("条目 {rel} 越界"));
        }
        bytes += size;
        entries.push(Entry {
            rel,
            size,
            offset,
        });
        pos = offset + size;
    }
    Ok((entries, bytes))
}

/// 把条目逐个写到 `dir`。`tick(文件名, 已写入字节)` 用于驱动进度条。
pub fn extract(
    path: &Path,
    entries: &[Entry],
    dir: &Path,
    mut tick: impl FnMut(&str, u64),
) -> Result<usize, String> {
    let mut f = File::open(path).map_err(|e| format!("打开 {} 失败：{e}", path.display()))?;
    let mut buf = vec![0u8; CHUNK];
    let mut written_total = 0u64;

    for e in entries {
        let target = dir.join(e.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建目录 {} 失败：{e}", parent.display()))?;
        }
        f.seek(SeekFrom::Start(e.offset)).map_err(|e| e.to_string())?;
        let mut out =
            File::create(&target).map_err(|e| format!("写入 {} 失败：{e}", target.display()))?;
        let mut left = e.size;
        while left > 0 {
            let want = left.min(CHUNK as u64) as usize;
            f.read_exact(&mut buf[..want]).map_err(|e| e.to_string())?;
            out.write_all(&buf[..want]).map_err(|e| e.to_string())?;
            left -= want as u64;
            written_total += want as u64;
            tick(&e.rel, written_total);
        }
        if e.size == 0 {
            tick(&e.rel, written_total);
        }
    }
    Ok(entries.len())
}

/// 自检用：给定 exe 路径判断它是不是一个带载荷的安装包。
pub fn has_payload(path: &Path) -> bool {
    File::open(path)
        .ok()
        .and_then(|f| f.metadata().ok().map(|m| (f, m.len())))
        .map(|(mut f, total)| read_footer(&mut f, total).is_ok())
        .unwrap_or(false)
}

/// 把 `src` 目录整个装进 `stub` 的尾部，写到 `out`。
///
/// `stub` 自己如果本来就带载荷，会先切掉——否则一份套一份，越包越大。
pub fn pack(stub_path: &Path, src: &Path, out: &Path) -> Result<(usize, u64, u64), String> {
    if !src.is_dir() {
        return Err(format!("{} 不是目录", src.display()));
    }
    let mut stub = fs::read(stub_path).map_err(|e| format!("读取 {} 失败：{e}", stub_path.display()))?;
    if let Some(start) = existing_payload_start(&stub) {
        stub.truncate(start as usize);
    }

    let mut files = Vec::new();
    collect(src, src, &mut files)?;
    files.sort();

    let mut w = File::create(out).map_err(|e| format!("创建 {} 失败：{e}", out.display()))?;
    w.write_all(&stub).map_err(|e| e.to_string())?;
    let start = stub.len() as u64;
    let mut written = 0u64;

    for rel in &files {
        let abs = rel_path(src, rel);
        let data = fs::read(&abs).map_err(|e| format!("读取 {} 失败：{e}", abs.display()))?;
        let name = rel.as_bytes();
        w.write_all(&(name.len() as u32).to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(name).map_err(|e| e.to_string())?;
        w.write_all(&(data.len() as u64).to_le_bytes())
            .map_err(|e| e.to_string())?;
        w.write_all(&data).map_err(|e| e.to_string())?;
        written += 4 + name.len() as u64 + 8 + data.len() as u64;
    }

    w.write_all(&start.to_le_bytes()).map_err(|e| e.to_string())?;
    w.write_all(&written.to_le_bytes())
        .map_err(|e| e.to_string())?;
    w.write_all(MAGIC).map_err(|e| e.to_string())?;
    w.flush().map_err(|e| e.to_string())?;

    let size = fs::metadata(out).map_err(|e| e.to_string())?.len();
    Ok((files.len(), written, size))
}

fn existing_payload_start(bin: &[u8]) -> Option<u64> {
    if bin.len() < FOOTER_LEN as usize {
        return None;
    }
    let f = &bin[bin.len() - 32..];
    if &f[16..32] != MAGIC {
        return None;
    }
    let start = u64::from_le_bytes(f[0..8].try_into().ok()?);
    if start < bin.len() as u64 {
        Some(start)
    } else {
        None
    }
}

fn rel_path(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for seg in rel.split('/') {
        p.push(seg);
    }
    p
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("读目录 {} 失败：{e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let ft = entry.file_type().map_err(|e| e.to_string())?;
        if ft.is_dir() {
            collect(root, &path, out)?;
        } else if ft.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| "路径不在根目录下".to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
    Ok(())
}

