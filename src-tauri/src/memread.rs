//! il2cpp `List` / `Dictionary` 的**只读读取器**（ADR-0212）。
//!
//! 这些布局随客户端构建变化（ADR-0047 §4 / ADR-0135）：`List` 的头是 `_items@0x10` / `_size@0x18`，
//! 数据从数组对象 `+0x20` 起；`ListDict` 与几种 `.NET Dictionary` 布局各不相同。每个读取器
//! 保留自己的上限、候选布局顺序与失败语义（跳过坏项 / 整张空 / 候选中止），只是把头解析、
//! 步长、校验与「按序试布局」收在这里。
//!
//! 这里不依赖 Windows：所有读取都走 [`MemSource`] —— 真实进程内存的适配器在 `memrounds.rs`
//! （`LiveMem(w::Handle)`），测试用 `FakeMem` 的稀疏字节内存。只有按字节地址写，测试才会
//! 真正经过这些偏移与步长。

/// 一个只读字节源。`read` 与 `w::read` 同语义：返回实际读到的字节数（可以少于 `buf.len()`）；
/// 一个字节都读不到才是 `None`。`string` 读一个 il2cpp `String`（`va` 是字符串对象地址）。
pub(crate) trait MemSource {
    fn read(&self, addr: usize, buf: &mut [u8]) -> Option<usize>;
    fn string(&self, va: u64) -> Option<String>;
}

/// 合法的对象指针范围（与 `w` 的地址校验同一口径）。
const PTR_MIN: u64 = 0x1_0000;
const PTR_MAX: u64 = 0x8000_0000_0000;

pub(crate) fn rd_i32<S: MemSource + ?Sized>(src: &S, va: usize) -> Option<i32> {
    let mut b = [0u8; 4];
    let got = src.read(va, &mut b)?;
    if got < 4 {
        return None;
    }
    Some(i32::from_le_bytes(b))
}

pub(crate) fn rd_u64<S: MemSource + ?Sized>(src: &S, va: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    let got = src.read(va, &mut b)?;
    if got < 8 {
        return None;
    }
    Some(u64::from_le_bytes(b))
}

/// 读 4 字节 float（`BattleController.m_realPlayTime` 这类）。
fn rd_f32<S: MemSource + ?Sized>(src: &S, va: usize) -> Option<f32> {
    rd_i32(src, va).map(|v| f32::from_bits(v as u32))
}

/// 读一个 `List` 的 `_size`（顺便校验 `_items` 是合法指针）。
pub(crate) fn list_size<S: MemSource + ?Sized>(src: &S, lp: u64) -> Option<i32> {
    if lp == 0 || !(PTR_MIN..PTR_MAX).contains(&lp) || lp & 7 != 0 {
        return None;
    }
    let items = rd_u64(src, lp as usize + 0x10)?;
    if items == 0 || !(PTR_MIN..PTR_MAX).contains(&items) {
        return None;
    }
    let n = rd_i32(src, lp as usize + 0x18)?;
    if (0..=100_000).contains(&n) {
        Some(n)
    } else {
        None
    }
}

/// `List<T>`：`_items@0x10`（数组）、`_size@0x18`；数组数据在 `+0x20`。
pub(crate) fn list_items<S: MemSource + ?Sized>(src: &S, list_va: u64, max: usize) -> Vec<u64> {
    if list_va == 0 {
        return Vec::new();
    }
    let Some(n) = rd_i32(src, list_va as usize + 0x18) else { return Vec::new() };
    if !(0..=4096).contains(&n) {
        return Vec::new();
    }
    let Some(arr) = rd_u64(src, list_va as usize + 0x10) else { return Vec::new() };
    if arr == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..(n as usize).min(max) {
        if let Some(v) = rd_u64(src, arr as usize + 0x20 + i * 8) {
            if v != 0 {
                out.push(v);
            }
        }
    }
    out
}

/// `List<int>`：和 `List<T>` 同一套头，但元素是**裸 int32、步长 4**。
pub(crate) fn list_i32<S: MemSource + ?Sized>(src: &S, list_va: u64, max: usize) -> Vec<i32> {
    if list_va == 0 {
        return Vec::new();
    }
    let Some(n) = rd_i32(src, list_va as usize + 0x18) else { return Vec::new() };
    if !(0..=512).contains(&n) {
        return Vec::new();
    }
    let Some(arr) = rd_u64(src, list_va as usize + 0x10) else { return Vec::new() };
    if arr == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..(n as usize).min(max) {
        if let Some(v) = rd_i32(src, arr as usize + 0x20 + i * 4) {
            out.push(v);
        }
    }
    out
}

/// 读一个 il2cpp `List<float>` 的前 `n` 个元素（`obj + off` 是那个 `List` 字段）。
///
/// 值类型元素内联在 `_items + 0x20`，必须先解一次 `_items`（ADR-0135）。
/// 读不到的元素给 `NaN`。
pub(crate) fn list_f32_of<S: MemSource + ?Sized>(
    src: &S,
    obj: usize,
    off: usize,
    n: usize,
) -> Vec<f32> {
    let lp = rd_u64(src, obj + off).unwrap_or(0) as usize;
    if lp == 0 {
        return Vec::new();
    }
    let size = rd_i32(src, lp + 0x18).unwrap_or(0);
    if size <= 0 {
        return Vec::new();
    }
    let arr = rd_u64(src, lp + 0x10).unwrap_or(0) as usize;
    if arr == 0 {
        return Vec::new();
    }
    (0..(size as usize).min(n))
        .map(|i| rd_f32(src, arr + 0x20 + i * 4).unwrap_or(f32::NAN))
        .collect()
}

/// **`ListDict<int, T>`**：头与 `List` 一样，条目从数组 `+0x20` 起、**每 16 字节一对**
/// （`key i32@0`、`value u64@8`）；跳过空键 / 空值。
pub(crate) fn list_dict_pairs<S: MemSource + ?Sized>(
    src: &S,
    lp: u64,
    max: usize,
) -> Vec<(i32, u64)> {
    if lp == 0 {
        return Vec::new();
    }
    let Some(n) = rd_i32(src, lp as usize + 0x18) else { return Vec::new() };
    if !(0..=64).contains(&n) {
        return Vec::new();
    }
    let Some(arr) = rd_u64(src, lp as usize + 0x10) else { return Vec::new() };
    if arr == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..(n as usize).min(max) {
        let e = arr as usize + 0x20 + i * 16;
        let Some(k) = rd_i32(src, e) else { continue };
        let Some(v) = rd_u64(src, e + 8) else { continue };
        if k == 0 || v == 0 {
            continue;
        }
        out.push((k, v));
    }
    out
}

/// **`ListDict<string, T>`**：与 int 键同一套头，每条 16 字节（`String* key@0`、`value@8`）。
pub(crate) fn list_dict_str_pairs<S: MemSource + ?Sized>(
    src: &S,
    lp: u64,
    max: usize,
) -> Vec<(String, u64)> {
    if lp == 0 {
        return Vec::new();
    }
    let Some(n) = rd_i32(src, lp as usize + 0x18) else { return Vec::new() };
    if !(0..=512).contains(&n) {
        return Vec::new();
    }
    let Some(arr) = rd_u64(src, lp as usize + 0x10) else { return Vec::new() };
    if arr == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..(n as usize).min(max) {
        let e = arr as usize + 0x20 + i * 16;
        let Some(k) = rd_u64(src, e).and_then(|p| src.string(p)) else { continue };
        let Some(v) = rd_u64(src, e + 8) else { continue };
        if k.is_empty() || v == 0 {
            continue;
        }
        out.push((k, v));
    }
    out
}

/// `Dictionary<int, T>` 的两套实机布局：`(条目步长, key 偏移, value 偏移)`。
const DICT_INT_LAYOUTS: [(usize, usize, usize); 2] = [(0x18, 8, 0x10), (0x10, 0, 8)];

fn dict_int_entries_layout<S: MemSource + ?Sized>(
    src: &S,
    dict: usize,
    max: usize,
    stride: usize,
    key_off: usize,
    val_off: usize,
) -> Vec<(i32, usize)> {
    if dict == 0 {
        return Vec::new();
    }
    let entries = rd_u64(src, dict + 0x18).unwrap_or(0) as usize;
    let count = rd_i32(src, dict + 0x20).unwrap_or(0).clamp(0, 64) as usize;
    if entries == 0 || count == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..count.min(max) {
        let e = entries + 0x20 + i * stride;
        let (Some(k), Some(v)) = (rd_i32(src, e + key_off), rd_u64(src, e + val_off)) else {
            continue;
        };
        if v == 0 {
            continue;
        }
        out.push((k, v as usize));
    }
    out
}

/// `Dictionary<int, T>`：先按 `(0x18, 8, 0x10)` 读，空才换 `(0x10, 0, 8)`。
pub(crate) fn dict_int_entries<S: MemSource + ?Sized>(
    src: &S,
    dict: usize,
    max: usize,
) -> Vec<(i32, usize)> {
    for (stride, key_off, val_off) in DICT_INT_LAYOUTS {
        let out = dict_int_entries_layout(src, dict, max, stride, key_off, val_off);
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// 同 [`dict_int_entries`]，但每个值都过一遍 `valid`：某套布局有通过验证的条目就返回它，
/// 否则换下一套布局。
///
/// 给「布局读出来不一定是对的，还要按类名认」的调用方用（`self_battle_status`）：
/// 先读、再过滤、没命中再换布局 —— 行为与旧的「`dict_int_entries` 取回后过滤、空了直调
/// 第二套布局」一致，但不把布局参数暴露给调用方。
pub(crate) fn dict_int_entries_validated<S: MemSource + ?Sized, F>(
    src: &S,
    dict: usize,
    max: usize,
    valid: F,
) -> Vec<(i32, usize)>
where
    F: Fn(usize) -> bool,
{
    for (stride, key_off, val_off) in DICT_INT_LAYOUTS {
        let out: Vec<(i32, usize)> = dict_int_entries_layout(src, dict, max, stride, key_off, val_off)
            .into_iter()
            .filter(|(_, v)| valid(*v))
            .collect();
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// 一条候选布局里读出来的一行：留下 / 跳过空槽 / 中止这套候选。
enum Row<T> {
    Keep(T),
    Skip,
    Abort,
}

/// 从 `arr + 0x20` 起按 `stride` 走 `count.min(max)` 条；`read` 决定每条是保留、跳过还是
/// 中止这套候选（返回 `None`）。
fn collect_rows<S: MemSource + ?Sized, T, F>(
    src: &S,
    arr: usize,
    count: usize,
    max: usize,
    stride: usize,
    mut read: F,
) -> Option<Vec<T>>
where
    F: FnMut(&S, usize) -> Row<T>,
{
    let mut out = Vec::new();
    for i in 0..count.min(max) {
        let e = arr + 0x20 + i * stride;
        match read(src, e) {
            Row::Keep(v) => out.push(v),
            Row::Skip => {}
            Row::Abort => return None,
        }
    }
    Some(out)
}

/// `Dictionary<int, T>` 的候选布局暴力试（引用型条目）。
///
/// `hashCode@0 · next@4 · key@8 · value@0x10`；hash<0 是空槽（跳过）；key 不合法 / 值不是
/// 合法指针就**中止这套候选**；第一套完整且非空的布局返回。候选布局顺序不能改。
pub(crate) fn dict_ref_entries<S: MemSource + ?Sized>(
    src: &S,
    dict: usize,
    max: usize,
) -> Vec<(i32, u64)> {
    // (count 偏移, entries 偏移, 条目步长)
    const LAYOUTS: [(usize, usize, usize); 3] =
        [(0x18, 0x40, 0x18), (0x20, 0x18, 0x28), (0x18, 0x28, 0x18)];
    if dict < 0x1_0000 {
        return Vec::new();
    }
    for (cnt_off, ent_off, stride) in LAYOUTS {
        let Some(count) = rd_i32(src, dict + cnt_off) else { continue };
        if !(1..=32).contains(&count) {
            continue;
        }
        let Some(arr) = rd_u64(src, dict + ent_off) else { continue };
        if !(PTR_MIN..PTR_MAX).contains(&arr) {
            continue;
        }
        let Some(out) = collect_rows(
            src,
            arr as usize,
            count as usize,
            max,
            stride,
            |src, e| {
                let (Some(hash), Some(k), Some(v)) =
                    (rd_i32(src, e), rd_i32(src, e + 8), rd_u64(src, e + 0x10))
                else {
                    return Row::Abort;
                };
                if hash < 0 {
                    return Row::Skip; // 空槽（删过的条目留 -1）
                }
                if !(0..=64).contains(&k) || !(PTR_MIN..PTR_MAX).contains(&v) {
                    return Row::Abort;
                }
                Row::Keep((k, v))
            },
        ) else {
            continue;
        };
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

/// 实机「键值直接交错」的 `Dictionary`：`dict+0x10` 指向的数组对象，`_size@0x18`、
/// 数据从 `+0x20` 起、每 `0x10` 一对（`key i32@0` / `value u64@8`）。
///
/// 任何一条读不到或不合法都整张返回空（不是跳过那一条）；键 `0..=64`、值是合法指针。
pub(crate) fn dict_pairs<S: MemSource + ?Sized>(
    src: &S,
    dict: usize,
    max: usize,
) -> Vec<(i32, u64)> {
    if dict < 0x1_0000 {
        return Vec::new();
    }
    let Some(arr) = rd_u64(src, dict + 0x10) else { return Vec::new() };
    if !(PTR_MIN..PTR_MAX).contains(&arr) {
        return Vec::new();
    }
    let Some(len) = rd_i32(src, arr as usize + 0x18) else { return Vec::new() };
    if !(1..=64).contains(&len) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..(len as usize).min(max) {
        let e = arr as usize + 0x20 + i * 0x10;
        let (Some(k), Some(v)) = (rd_i32(src, e), rd_u64(src, e + 8)) else {
            return Vec::new();
        };
        if !(0..=64).contains(&k) || !(PTR_MIN..PTR_MAX).contains(&v) {
            return Vec::new();
        }
        out.push((k, v));
    }
    out
}

/// `Dictionary<int, T>` 的**候选布局暴力试**（引用型条目，条目 0x18 字节）：
/// count 试 `0x18` / `0x20` 两个偏移；entries 在 `+0x18..=+0x50` 里按 8 字节逐个试
/// （跳过 count 占用处），数组长度必须在 `count..=4096`，键 `0..=64`、值 ≥ `0x10000`。
/// 任一坏行中止这套候选；第一套完整通过的候选返回（哪怕 `max == 0`，也返回空）。
pub(crate) fn dict_entries<S: MemSource + ?Sized>(
    src: &S,
    dict_va: usize,
    max: usize,
) -> Vec<(i32, u64)> {
    for cnt_off in [0x18usize, 0x20] {
        let Some(count) = rd_i32(src, dict_va + cnt_off) else { continue };
        if !(0..=64).contains(&count) {
            continue;
        }
        if count == 0 {
            return Vec::new();
        }
        // +0x10 是 `buckets`（int[]，长度也 ≥ count），必须跳过；剩下的指针逐个验条目
        for ent_off in (0x18..=0x50usize).step_by(8) {
            if ent_off == cnt_off || ent_off == cnt_off + 4 {
                continue;
            }
            let Some(p) = rd_u64(src, dict_va + ent_off) else { continue };
            if p < 0x1_0000 {
                continue;
            }
            let Some(len) = rd_i32(src, p as usize + 0x18) else { continue };
            if !(count..=4096).contains(&len) {
                continue;
            }
            let Some(rows) = collect_rows(
                src,
                p as usize,
                count as usize,
                max,
                0x18,
                |src, e| {
                    let (Some(k), Some(v)) = (rd_i32(src, e + 8), rd_u64(src, e + 0x10)) else {
                        return Row::Abort;
                    };
                    // 键（玩家序号 / 回合号）都很小；值必须是对象指针
                    if !(0..=64).contains(&k) || v < 0x1_0000 {
                        return Row::Abort;
                    }
                    Row::Keep((k, v))
                },
            ) else {
                continue;
            };
            return rows;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// 稀疏字节内存：按地址写字节；缺失的字节按读不到处理（与 `ReadProcessMemory` 的部分读同形）。
    #[derive(Default)]
    struct FakeMem {
        bytes: BTreeMap<usize, u8>,
        strings: BTreeMap<u64, String>,
    }

    impl FakeMem {
        fn put_bytes(&mut self, addr: usize, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                self.bytes.insert(addr + i, *b);
            }
        }
        fn put_i32(&mut self, addr: usize, v: i32) {
            self.put_bytes(addr, &v.to_le_bytes());
        }
        fn put_u64(&mut self, addr: usize, v: u64) {
            self.put_bytes(addr, &v.to_le_bytes());
        }
        fn put_f32(&mut self, addr: usize, v: f32) {
            self.put_bytes(addr, &v.to_le_bytes());
        }
        fn put_string(&mut self, addr: u64, s: &str) {
            self.strings.insert(addr, s.to_owned());
        }
    }

    impl MemSource for FakeMem {
        fn read(&self, addr: usize, buf: &mut [u8]) -> Option<usize> {
            let mut got = 0;
            while got < buf.len() {
                match self.bytes.get(&(addr + got)) {
                    Some(b) => {
                        buf[got] = *b;
                        got += 1;
                    }
                    None => break,
                }
            }
            if got == 0 {
                None
            } else {
                Some(got)
            }
        }
        fn string(&self, va: u64) -> Option<String> {
            self.strings.get(&va).cloned()
        }
    }

    const LP: u64 = 0x10_000;
    const DICT: usize = 0x30_000;
    const ARR: usize = 0x20_000;
    const ARR2: usize = 0x21_000;
    const ARR3: usize = 0x22_000;
    const OBJ: usize = 0x40_000;
    const VAL1: u64 = 0x50_000;
    const VAL2: u64 = 0x51_000;

    /// 写一个 `List` 头：`_items@0x10`、`_size@0x18`。
    fn put_list(m: &mut FakeMem, lp: u64, arr: usize, size: i32) {
        m.put_u64(lp as usize + 0x10, arr as u64);
        m.put_i32(lp as usize + 0x18, size);
    }

    #[test]
    fn list_size_校验头与上限() {
        let mut m = FakeMem::default();
        put_list(&mut m, LP, ARR, 3);
        assert_eq!(list_size(&m, LP), Some(3));
        assert_eq!(list_size(&m, 0), None);
        assert_eq!(list_size(&m, LP + 1), None); // 未对齐
        assert_eq!(list_size(&m, 0x8000_0000_0000), None); // 越界

        let mut bad = FakeMem::default();
        bad.put_i32(LP as usize + 0x18, 3); // `_items` 没写 → 0
        assert_eq!(list_size(&bad, LP), None);

        put_list(&mut m, LP, ARR, -1);
        assert_eq!(list_size(&m, LP), None);
        put_list(&mut m, LP, ARR, 100_000);
        assert_eq!(list_size(&m, LP), Some(100_000));
        put_list(&mut m, LP, ARR, 100_001);
        assert_eq!(list_size(&m, LP), None);
    }

    #[test]
    fn list_items_步长8与跳过空元素() {
        let mut m = FakeMem::default();
        put_list(&mut m, LP, ARR, 3);
        m.put_u64(ARR + 0x20, 0x1000);
        m.put_u64(ARR + 0x28, 0);
        m.put_u64(ARR + 0x30, 0x2000);
        assert_eq!(list_items(&m, LP, 10), vec![0x1000, 0x2000]);
        assert_eq!(list_items(&m, LP, 1), vec![0x1000]);
        m.put_u64(ARR + 0x28, 0x3000);
        assert_eq!(list_items(&m, LP, 10), vec![0x1000, 0x3000, 0x2000]);
        assert!(list_items(&m, 0, 10).is_empty());

        put_list(&mut m, LP, ARR, 4096);
        assert_eq!(list_items(&m, LP, 2), vec![0x1000, 0x3000]);
        put_list(&mut m, LP, ARR, 4097);
        assert!(list_items(&m, LP, 10).is_empty());
    }

    #[test]
    fn list_i32_步长4与上限() {
        let mut m = FakeMem::default();
        put_list(&mut m, LP, ARR, 3);
        m.put_i32(ARR + 0x20, 0);
        m.put_i32(ARR + 0x24, 7);
        m.put_i32(ARR + 0x28, -2);
        assert_eq!(list_i32(&m, LP, 10), vec![0, 7, -2]);
        assert_eq!(list_i32(&m, LP, 2), vec![0, 7]);
        put_list(&mut m, LP, ARR, 513);
        assert!(list_i32(&m, LP, 10).is_empty());
    }

    #[test]
    fn list_f32_of_先解_items_读不到给_nan() {
        let mut m = FakeMem::default();
        m.put_u64(OBJ + 0x38, LP);
        put_list(&mut m, LP, ARR, 3);
        m.put_f32(ARR + 0x20, 1.5);
        m.put_f32(ARR + 0x24, 2.5);
        let v = list_f32_of(&m, OBJ, 0x38, 10);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0], 1.5);
        assert_eq!(v[1], 2.5);
        assert!(v[2].is_nan());
        assert_eq!(list_f32_of(&m, OBJ, 0x38, 2), vec![1.5, 2.5]);

        put_list(&mut m, LP, ARR, 0);
        assert!(list_f32_of(&m, OBJ, 0x38, 10).is_empty());
        // obj+off 没写 → lp = 0
        assert!(list_f32_of(&m, OBJ, 0x40, 10).is_empty());
    }

    #[test]
    fn list_dict_pairs_跳过空键值() {
        let mut m = FakeMem::default();
        put_list(&mut m, LP, ARR, 4);
        let e0 = ARR + 0x20;
        m.put_i32(e0, 1);
        m.put_u64(e0 + 8, VAL1);
        let e1 = e0 + 16;
        m.put_i32(e1, 0);
        m.put_u64(e1 + 8, VAL2);
        let e2 = e0 + 32;
        m.put_i32(e2, 2);
        m.put_u64(e2 + 8, 0);
        let e3 = e0 + 48;
        m.put_i32(e3, 3);
        m.put_u64(e3 + 8, VAL2);
        assert_eq!(list_dict_pairs(&m, LP, 10), vec![(1, VAL1), (3, VAL2)]);
        assert_eq!(list_dict_pairs(&m, LP, 1), vec![(1, VAL1)]);

        put_list(&mut m, LP, ARR, 65);
        assert!(list_dict_pairs(&m, LP, 10).is_empty());
        put_list(&mut m, LP, ARR, 64);
        assert!(!list_dict_pairs(&m, LP, 10).is_empty());
    }

    #[test]
    fn list_dict_str_pairs_字符串键与空键() {
        let mut m = FakeMem::default();
        put_list(&mut m, LP, ARR, 3);
        let e0 = ARR + 0x20;
        m.put_u64(e0, 0x60_000);
        m.put_u64(e0 + 8, VAL1);
        m.put_string(0x60_000, "enemy_a");
        let e1 = e0 + 16;
        m.put_u64(e1, 0x60_100); // 没有字符串映射 → 读不到键 → 跳过
        m.put_u64(e1 + 8, VAL2);
        let e2 = e0 + 32;
        m.put_u64(e2, 0x60_200);
        m.put_u64(e2 + 8, 0); // 空值 → 跳过
        m.put_string(0x60_200, "enemy_b");
        assert_eq!(
            list_dict_str_pairs(&m, LP, 10),
            vec![("enemy_a".to_string(), VAL1)]
        );

        put_list(&mut m, LP, ARR, 513);
        assert!(list_dict_str_pairs(&m, LP, 10).is_empty());
    }

    #[test]
    fn dict_int_entries_两套布局与上限() {
        // 布局 1：stride 0x18、key@+8、value@+0x10
        let mut m = FakeMem::default();
        m.put_u64(DICT + 0x18, ARR as u64);
        m.put_i32(DICT + 0x20, 2);
        let e0 = ARR + 0x20;
        m.put_i32(e0 + 8, 1);
        m.put_u64(e0 + 0x10, VAL1);
        let e1 = e0 + 0x18;
        m.put_i32(e1 + 8, 2);
        m.put_u64(e1 + 0x10, 0); // 空值跳过
        assert_eq!(dict_int_entries(&m, DICT, 8), vec![(1, VAL1 as usize)]);
        assert_eq!(dict_int_entries(&m, DICT, 1), vec![(1, VAL1 as usize)]);

        // 布局 1 读不到值 → 换布局 2（stride 0x10、key@0、value@+8）
        let mut m2 = FakeMem::default();
        m2.put_u64(DICT + 0x18, ARR as u64);
        m2.put_i32(DICT + 0x20, 1);
        m2.put_i32(ARR + 0x20, 7);
        m2.put_u64(ARR + 0x28, VAL2);
        assert_eq!(dict_int_entries(&m2, DICT, 8), vec![(7, VAL2 as usize)]);

        // count 负数 clamp 成 0；entries 为 0 → 空
        let mut m3 = FakeMem::default();
        m3.put_u64(DICT + 0x18, ARR as u64);
        m3.put_i32(DICT + 0x20, -5);
        assert!(dict_int_entries(&m3, DICT, 8).is_empty());
        let mut m4 = FakeMem::default();
        m4.put_i32(DICT + 0x20, 2);
        assert!(dict_int_entries(&m4, DICT, 8).is_empty());
    }

    #[test]
    fn dict_int_entries_validated_先过滤再换布局() {
        let mut m = FakeMem::default();
        m.put_u64(DICT + 0x18, ARR as u64);
        m.put_i32(DICT + 0x20, 1);
        let e = ARR + 0x20;
        m.put_i32(e, 7); // 布局 2 的 key
        m.put_u64(e + 8, 1); // 布局 1 的 key（低 4 字节）/ 布局 2 的 value
        m.put_u64(e + 0x10, VAL1); // 布局 1 的 value

        // 布局 1 命中：(1, VAL1)
        assert_eq!(
            dict_int_entries_validated(&m, DICT, 8, |v| v == VAL1 as usize),
            vec![(1, VAL1 as usize)]
        );
        // 布局 1 被过滤掉 → 布局 2：(7, 1)
        assert_eq!(
            dict_int_entries_validated(&m, DICT, 8, |v| v == 1),
            vec![(7, 1)]
        );
        // 两套都不通过 → 空
        assert!(dict_int_entries_validated(&m, DICT, 8, |_| false).is_empty());
    }

    #[test]
    fn dict_ref_entries_三套布局与坏行中止() {
        // 布局 1 (count@0x18, entries@0x40, stride 0x18)
        let mut m = FakeMem::default();
        m.put_i32(DICT + 0x18, 2);
        m.put_u64(DICT + 0x40, ARR as u64);
        let e0 = ARR + 0x20;
        m.put_i32(e0, 1);
        m.put_i32(e0 + 8, 3);
        m.put_u64(e0 + 0x10, VAL1);
        let e1 = e0 + 0x18;
        m.put_i32(e1, -1); // 空槽：hash 读得到才跳过（三个字段都要可读）
        m.put_i32(e1 + 8, 0);
        m.put_u64(e1 + 0x10, 0);
        assert_eq!(dict_ref_entries(&m, DICT, 8), vec![(3, VAL1)]);

        // 布局 1 的 value 不是合法指针 → 中止该候选（没有后续命中 → 空）
        let mut bad = FakeMem::default();
        bad.put_i32(DICT + 0x18, 1);
        bad.put_u64(DICT + 0x40, ARR as u64);
        bad.put_i32(ARR + 0x20, 1);
        bad.put_i32(ARR + 0x28, 3);
        bad.put_u64(ARR + 0x30, 0x1000);
        bad.put_i32(DICT + 0x20, 0); // 布局 2 count 不合法
        bad.put_u64(DICT + 0x28, 0); // 布局 3 entries 不合法
        assert!(dict_ref_entries(&bad, DICT, 8).is_empty());

        // 布局 2 (count@0x20, entries@0x18, stride 0x28)：dict+0x18 的低 32 位当作布局 1 的 count
        // 是 ARR2 的地址 → 不合法，所以直接走到布局 2。
        let mut m2 = FakeMem::default();
        m2.put_u64(DICT + 0x18, ARR2 as u64);
        m2.put_i32(DICT + 0x20, 1);
        let e2 = ARR2 + 0x20;
        m2.put_i32(e2, 1);
        m2.put_i32(e2 + 8, 4);
        m2.put_u64(e2 + 0x10, VAL2);
        assert_eq!(dict_ref_entries(&m2, DICT, 8), vec![(4, VAL2)]);

        // 布局 3 (count@0x18, entries@0x28, stride 0x18)：布局 1 entries 无效、布局 2 count 不合法
        let mut m3 = FakeMem::default();
        m3.put_i32(DICT + 0x18, 1);
        m3.put_u64(DICT + 0x40, 0); // 布局 1 entries 不合法
        m3.put_i32(DICT + 0x20, 0); // 布局 2 count 不合法
        m3.put_u64(DICT + 0x28, ARR3 as u64);
        let e3 = ARR3 + 0x20;
        m3.put_i32(e3, 1);
        m3.put_i32(e3 + 8, 5);
        m3.put_u64(e3 + 0x10, VAL1);
        assert_eq!(dict_ref_entries(&m3, DICT, 8), vec![(5, VAL1)]);

        assert!(dict_ref_entries(&m3, 0x1000, 8).is_empty());
    }

    #[test]
    fn dict_pairs_整张失败与上限() {
        let mut m = FakeMem::default();
        m.put_u64(DICT + 0x10, ARR as u64);
        m.put_i32(ARR + 0x18, 2);
        let e0 = ARR + 0x20;
        m.put_i32(e0, 1);
        m.put_u64(e0 + 8, VAL1);
        let e1 = e0 + 0x10;
        m.put_i32(e1, 2);
        m.put_u64(e1 + 8, VAL2);
        assert_eq!(dict_pairs(&m, DICT, 8), vec![(1, VAL1), (2, VAL2)]);
        assert_eq!(dict_pairs(&m, DICT, 1), vec![(1, VAL1)]);

        // 任一不合法 → 整张空（前面那条合法也不算）
        m.put_i32(e1, 65);
        assert!(dict_pairs(&m, DICT, 8).is_empty());
        m.put_i32(e1, 2);
        m.put_u64(e1 + 8, 0x1000); // 值不是合法指针
        assert!(dict_pairs(&m, DICT, 8).is_empty());

        m.put_u64(e1 + 8, VAL2);
        m.put_i32(ARR + 0x18, 65);
        assert!(dict_pairs(&m, DICT, 8).is_empty());
        m.put_i32(ARR + 0x18, 0);
        assert!(dict_pairs(&m, DICT, 8).is_empty());
        assert!(dict_pairs(&m, 0x1000, 8).is_empty());
    }

    #[test]
    fn dict_entries_按_count与_entries_偏移扫描() {
        // count 在 0x18，entries 指针在 0x28
        let mut m = FakeMem::default();
        m.put_i32(DICT + 0x18, 2);
        m.put_u64(DICT + 0x28, ARR as u64);
        m.put_i32(ARR + 0x18, 2);
        let e0 = ARR + 0x20;
        m.put_i32(e0 + 8, 1);
        m.put_u64(e0 + 0x10, VAL1);
        let e1 = e0 + 0x18;
        m.put_i32(e1 + 8, 2);
        m.put_u64(e1 + 0x10, VAL2);
        assert_eq!(dict_entries(&m, DICT, 8), vec![(1, VAL1), (2, VAL2)]);

        // 前一个 entries 候选（0x20）坏行中止，后面（0x28）有效
        let mut bad = FakeMem::default();
        bad.put_i32(DICT + 0x18, 1);
        bad.put_u64(DICT + 0x20, ARR2 as u64);
        bad.put_i32(ARR2 + 0x18, 1);
        bad.put_i32(ARR2 + 0x28, 99); // 键 99 不合法 → 中止这个候选
        bad.put_u64(DICT + 0x28, ARR as u64);
        bad.put_i32(ARR + 0x18, 1);
        bad.put_i32(ARR + 0x28, 5);
        bad.put_u64(ARR + 0x30, VAL1);
        assert_eq!(dict_entries(&bad, DICT, 8), vec![(5, VAL1)]);

        // count 在 0x20：dict+0x18 放一个不合法的 count，才会走到第二个 count 偏移
        let mut m2 = FakeMem::default();
        m2.put_i32(DICT + 0x18, 100);
        m2.put_i32(DICT + 0x20, 1);
        m2.put_u64(DICT + 0x30, ARR as u64);
        m2.put_i32(ARR + 0x18, 1);
        m2.put_i32(ARR + 0x28, 6);
        m2.put_u64(ARR + 0x30, VAL2);
        assert_eq!(dict_entries(&m2, DICT, 8), vec![(6, VAL2)]);

        // count 0 → 空；数组长度不匹配 → 没有候选通过
        let mut m3 = FakeMem::default();
        m3.put_i32(DICT + 0x18, 0);
        assert!(dict_entries(&m3, DICT, 8).is_empty());
        let mut m4 = FakeMem::default();
        m4.put_i32(DICT + 0x18, 2);
        m4.put_u64(DICT + 0x28, ARR as u64);
        m4.put_i32(ARR + 0x18, 1); // len < count
        assert!(dict_entries(&m4, DICT, 8).is_empty());
    }
}
