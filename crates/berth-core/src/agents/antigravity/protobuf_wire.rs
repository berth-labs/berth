//! Minimal protobuf wire codec. Unknown fields and truncated input are skipped; decoding never traps.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Varint(u64),
    Fixed64(u64),
    LengthDelimited(Vec<u8>),
    Fixed32(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub number: i32,
    pub value: Value,
}

impl Field {
    pub fn new(number: i32, value: Value) -> Self {
        Self { number, value }
    }

    pub fn varint(number: i32, value: u64) -> Self {
        Self { number, value: Value::Varint(value) }
    }

    pub fn length_delimited(number: i32, bytes: impl Into<Vec<u8>>) -> Self {
        Self { number, value: Value::LengthDelimited(bytes.into()) }
    }
}

pub enum ProtobufWire {}

impl ProtobufWire {
    pub fn encode(fields: &[Field]) -> Vec<u8> {
        let mut data = Vec::new();
        for field in fields {
            let wire: u8 = match &field.value {
                Value::Varint(_) => 0,
                Value::Fixed64(_) => 1,
                Value::LengthDelimited(_) => 2,
                Value::Fixed32(_) => 5,
            };
            append_varint(((field.number as u64) << 3) | u64::from(wire), &mut data);
            match &field.value {
                Value::Varint(value) => append_varint(*value, &mut data),
                Value::Fixed64(value) => append_fixed64(*value, &mut data),
                Value::LengthDelimited(bytes) => {
                    append_varint(bytes.len() as u64, &mut data);
                    data.extend_from_slice(bytes);
                }
                Value::Fixed32(value) => append_fixed32(*value, &mut data),
            }
        }
        data
    }

    pub fn decode(data: &[u8]) -> Vec<Field> {
        let mut offset = 0usize;
        let mut fields = Vec::new();
        while offset < data.len() {
            let Some(tag) = read_varint(data, &mut offset) else { break };
            let number = (tag >> 3) as i64;
            if number <= 0 || number > i64::from(i32::MAX) {
                break;
            }
            let number = number as i32;
            let wire = (tag & 0x07) as u8;
            match wire {
                0 => {
                    let Some(value) = read_varint(data, &mut offset) else { return fields };
                    fields.push(Field { number, value: Value::Varint(value) });
                }
                1 => {
                    if offset + 8 > data.len() {
                        return fields;
                    }
                    let mut value = 0u64;
                    for index in 0..8 {
                        value |= u64::from(data[offset + index]) << (8 * index);
                    }
                    offset += 8;
                    fields.push(Field { number, value: Value::Fixed64(value) });
                }
                2 => {
                    let Some(length) = read_varint(data, &mut offset) else { return fields };
                    if length > (data.len() - offset) as u64 {
                        return fields;
                    }
                    let end = offset + length as usize;
                    fields.push(Field { number, value: Value::LengthDelimited(data[offset..end].to_vec()) });
                    offset = end;
                }
                5 => {
                    if offset + 4 > data.len() {
                        return fields;
                    }
                    let mut value = 0u32;
                    for index in 0..4 {
                        value |= u32::from(data[offset + index]) << (8 * index);
                    }
                    offset += 4;
                    fields.push(Field { number, value: Value::Fixed32(value) });
                }
                3 => {
                    // Deprecated start-group: skip until the matching end-group or the end of the buffer.
                    skip_group(data, &mut offset, 1);
                }
                4 => {}
                _ => return fields,
            }
        }
        fields
    }

    pub fn first_varint(fields: &[Field], number: i32) -> Option<u64> {
        for field in fields.iter().filter(|f| f.number == number) {
            if let Value::Varint(value) = field.value {
                return Some(value);
            }
        }
        None
    }

    pub fn first_bytes<'a>(fields: &'a [Field], number: i32) -> Option<&'a [u8]> {
        for field in fields.iter().filter(|f| f.number == number) {
            if let Value::LengthDelimited(ref value) = field.value {
                return Some(value.as_slice());
            }
        }
        None
    }

    pub fn first_string(fields: &[Field], number: i32) -> Option<String> {
        let bytes = Self::first_bytes(fields, number)?;
        Self::utf8_text(bytes)
    }

    pub fn nested(fields: &[Field], number: i32) -> Vec<Field> {
        let Some(bytes) = Self::first_bytes(fields, number) else { return Vec::new() };
        Self::decode(bytes)
    }

    /// Collects nested length-delimited UTF-8 strings. Nested messages are walked; unknown bytes are ignored.
    pub fn harvest_strings(data: &[u8]) -> Vec<String> {
        Self::harvest_strings_depth(data, 0)
    }

    fn harvest_strings_depth(data: &[u8], depth: usize) -> Vec<String> {
        if depth >= 8 || data.is_empty() {
            return Vec::new();
        }
        let fields = Self::decode(data);
        if fields.is_empty() {
            if let Some(text) = Self::utf8_text(data) {
                return vec![text];
            }
            return Vec::new();
        }
        let mut strings = Vec::new();
        for field in &fields {
            let Value::LengthDelimited(ref bytes) = field.value else { continue };
            if Self::looks_like_message(bytes) {
                strings.extend(Self::harvest_strings_depth(bytes, depth + 1));
            }
            if let Some(text) = Self::utf8_text(bytes) {
                if !text.is_empty() {
                    strings.push(text);
                }
            }
        }
        strings
    }

    pub fn utf8_text(data: &[u8]) -> Option<String> {
        if data.is_empty() {
            return None;
        }
        let text = std::str::from_utf8(data).ok()?;
        if text.chars().any(|c| c == '\0') {
            return None;
        }
        let scalars: Vec<char> = text.chars().collect();
        let allowed_controls = ['\t', '\n', '\r'];
        let bad = scalars
            .iter()
            .filter(|c| c.is_control() && !allowed_controls.contains(c))
            .count();
        if bad > 0 && bad * 2 >= scalars.len() {
            return None;
        }
        Some(text.to_string())
    }

    pub fn looks_like_message(data: &[u8]) -> bool {
        if data.is_empty() {
            return false;
        }
        let mut offset = 0usize;
        let mut count = 0usize;
        while offset < data.len() {
            let Some(tag) = read_varint(data, &mut offset) else { return false };
            let number = tag >> 3;
            let wire = (tag & 0x07) as u8;
            if number == 0 || number >= 10_000 {
                return false;
            }
            match wire {
                0 => {
                    if read_varint(data, &mut offset).is_none() {
                        return false;
                    }
                }
                1 => {
                    if offset + 8 > data.len() {
                        return false;
                    }
                    offset += 8;
                }
                2 => {
                    let Some(length) = read_varint(data, &mut offset) else { return false };
                    if length > (data.len() - offset) as u64 {
                        return false;
                    }
                    offset += length as usize;
                }
                5 => {
                    if offset + 4 > data.len() {
                        return false;
                    }
                    offset += 4;
                }
                _ => return false,
            }
            count += 1;
        }
        count > 0 && offset == data.len()
    }
}

fn append_varint(mut value: u64, data: &mut Vec<u8>) {
    while value >= 0x80 {
        data.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    data.push(value as u8);
}

fn append_fixed64(mut value: u64, data: &mut Vec<u8>) {
    for _ in 0..8 {
        data.push((value & 0xFF) as u8);
        value >>= 8;
    }
}

fn append_fixed32(mut value: u32, data: &mut Vec<u8>) {
    for _ in 0..4 {
        data.push((value & 0xFF) as u8);
        value >>= 8;
    }
}

fn read_varint(bytes: &[u8], offset: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while *offset < bytes.len() {
        let byte = bytes[*offset];
        *offset += 1;
        result |= u64::from(byte & 0x7F).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn skip_group(bytes: &[u8], offset: &mut usize, depth: usize) {
    if depth >= 16 {
        *offset = bytes.len();
        return;
    }
    while *offset < bytes.len() {
        let Some(tag) = read_varint(bytes, offset) else { return };
        let wire = (tag & 0x07) as u8;
        match wire {
            0 => {
                let _ = read_varint(bytes, offset);
            }
            1 => {
                *offset = (*offset + 8).min(bytes.len());
            }
            2 => {
                let Some(length) = read_varint(bytes, offset) else { return };
                let remaining = (bytes.len() - *offset) as u64;
                let step = length.min(remaining) as usize;
                *offset = (*offset).saturating_add(step).min(bytes.len());
            }
            3 => skip_group(bytes, offset, depth + 1),
            4 => return,
            5 => {
                *offset = (*offset + 4).min(bytes.len());
            }
            _ => return,
        }
    }
}
