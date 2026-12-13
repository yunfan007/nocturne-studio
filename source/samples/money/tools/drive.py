"""按"输出安静下来就喂下一行"的方式驱动 Money.krt 的交互流程。

用法：python tools/drive.py <data-dir> <script-file>
脚本一行一条输入；`#` 开头是注释。会原样回显全部输出，退出码取程序退出码。

为什么不用固定管道：程序有若干 `pause()` 和"编号越界重问"，
一上来把整串输入灌进去必然错位；这里等 stdout 静默 120ms 再写下一行，
等价于人坐在终端前逐条敲。
"""
import subprocess
import sys
import threading
import time

KC = r"F:\个人项目\Penumbra\krait\target\debug\kc.exe"
KR = r"F:\个人项目\Penumbra\apps\money\Money.krt"


def main() -> int:
    data = sys.argv[1]
    steps = []
    with open(sys.argv[2], encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if line.startswith("#"):
                continue
            steps.append(line)

    p = subprocess.Popen(
        [KC, "run", KR, "--", "--data", data, "--plain"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        cwd=r"F:\个人项目\Penumbra\apps\money",
    )
    buf = bytearray()
    lock = threading.Lock()

    def reader():
        while True:
            chunk = p.stdout.read(1)
            if not chunk:
                break
            with lock:
                buf.extend(chunk)
            sys.stdout.buffer.write(chunk)
            sys.stdout.flush()

    t = threading.Thread(target=reader, daemon=True)
    t.start()

    for i, s in enumerate(steps):
        last = -1
        while True:
            time.sleep(0.12)
            with lock:
                n = len(buf)
            if n == last:
                break
            last = n
            if p.poll() is not None:
                break
        if p.poll() is not None:
            break
        sys.stderr.write(f"[drive] #{i} << {s!r}\n")
        sys.stderr.flush()
        p.stdin.write((s + "\n").encode("utf-8"))
        p.stdin.flush()

    try:
        p.wait(timeout=10)
    except subprocess.TimeoutExpired:
        p.kill()
    t.join(timeout=2)
    return p.returncode or 0


if __name__ == "__main__":
    sys.exit(main())
