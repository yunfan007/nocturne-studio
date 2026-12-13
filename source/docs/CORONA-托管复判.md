# CORONA：托管簇的试删除复判

**一句话**：`ESCROW` 不再是终态。托管只活一个安全点，下一轮返回边界由 CORONA 复判一次——证据回到零就整簇回收，仍在就交回普通裁决。

## 为什么改

旧实现的托管是终态：`escrow_cluster` 一旦打上标记，`classify_cluster` 就一直返回 `Escrow("escrowed")`，簇再也回不到回收路径。后果有两个：

- 长跑程序（工控、服务、常驻采集）里，环只能等进程退出才回收，内存曲线单调上涨；
- 编程者必须主动写 weak / safe 才能避免，而这门语言的卖点恰恰是“不写 free 也不会漏”。

所以借 CLA-SCC 的算法（试删除 + 簇可达性），但**只当兜底，不当策略**，并且换名字：CLA-SCC 是 rc.2–rc.7 的策略名，复活它会让"为什么抛弃 CLA-SCC"那章变成假话。

## 规则

1. **触发**：每个函数返回边界，在 `verdict_pass` **之前**跑 `corona_pass`。先复判旧的，再裁决新的，一个新托管的簇不会被当场回收（否则托管等于没意义）。
2. **活对象集**：从当前帧槽位与操作数栈出发做一次可达遍历，得到 `live`。
3. **判据**：数**活对象**指向簇内的强边 `live_external_in`。
   - 为 0 → 整簇回收，按对象 id 升序析构，日志 `CORONA reclaim cluster #<root> members=<n>`；
   - 不为 0 → 解除托管，交回普通裁决，日志 `CORONA release cluster #<root> members=<n> live_in=<k>`。
4. **例外**：簇里有显式 `cycle(external, …)` 登记的对象，一律跳过——那是声明式泄漏，规范允许，不归 CORONA 管。
5. **上界**：单次最多处理 32 个托管簇（`CORONA_CLUSTERS_PER_PASS`）；单簇成员超过 32（`CORONA_MAX_INLINE`）时，普通裁决直接转托管，把代价摊到后续边界。这是"返回边界不卡住"的硬线，不是性能调参。
6. **不动的东西**：不移动对象、不压缩、不暂停其他线程（本来就单线程）、不接管普通堆。

## 与既有机制的关系

- `cluster_external_in` 数的是**全部**入边，包括已经死掉的持有者；CORONA 要的是**活**入边。两者并存，各管一段，不要合并。
- `Retain` 本来就是每个边界重判，不需要额外处理；需要解锁的只有 `escrowed` 这一个粘滞标记。
- ARC-GC 一侧不受影响：跨策略那两条（VERDICT 引 ARC 钉根、ARC 引 VERDICT 算 external_in）不变。

## 验证

`dev\tests\run_corona.ps1`，三条：

```
ok   small_ring_inline                 3 节环，内联裁决，0 次托管
ok   big_ring_escrow_then_reclaim      40 节环（80 对象）→ 托管 → CORONA 回收 1 簇 80 对象
ok   three_rounds_no_accumulation      三轮 → 3 次回收共 240 对象，存活 0
```

`pnb run` 新增一行摘要：`堆槽 峰值 X / 存活 Y；CORONA 回收 N 簇 M 对象`。

## 已知遗留（下一步）

`堆槽 峰值` 暴露了一个真问题：对象槽**只增不复用**，回收只把对象标记为死，`objs` 这个 Vec 仍按分配量线性增长。存活对象不涨（`存活 0`），但地址空间与页表会随运行时长涨。对常驻程序，这比"回收晚一点"更致命，需要给 Heap 加空闲槽链表与代际校验。这条记在 `docs\失败项清单.md`。
