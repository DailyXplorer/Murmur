//! The corpus format.

pub const FIELD: char = '\u{1f}';
pub const ITEM: char = '\u{1e}';

/// The records of a corpus file.
pub fn records(bytes: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut records = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (head, tail) = rest.split_at_checked(4).ok_or("cut record length")?;
        let len = u32::from_le_bytes(head.try_into().expect("four bytes")) as usize;
        let (record, tail) = tail.split_at_checked(len).ok_or("cut record")?;
        records.push(record);
        rest = tail;
    }
    Ok(records)
}

pub fn push_record(out: &mut Vec<u8>, record: &[u8]) {
    out.extend((record.len() as u32).to_le_bytes());
    out.extend(record);
}

/// Reads numbers off the front of a record.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, len: usize) -> &'a [u8] {
        let (head, tail) = self.0.split_at(len);
        self.0 = tail;
        head
    }

    pub fn u32(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).try_into().expect("four bytes")) as usize
    }

    pub fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take(8).try_into().expect("eight bytes"))
    }

    pub fn f32s(&mut self, count: usize) -> Vec<f32> {
        self.take(count * 4)
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().expect("four bytes")))
            .collect()
    }

    pub fn rest_f32s(&mut self) -> Vec<f32> {
        self.f32s(self.0.len() / 4)
    }
}
