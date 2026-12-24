//! Reading the protobuf messages HoYoverse's lists are written in: only what they use.

/// One field of a message.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

impl<'a> Value<'a> {
    pub fn number(self) -> u64 {
        match self {
            Value::Number(n) => n,
            Value::Bytes(_) => 0,
        }
    }

    pub fn bytes(self) -> &'a [u8] {
        match self {
            Value::Bytes(b) => b,
            Value::Number(_) => &[],
        }
    }

    pub fn text(self) -> Result<&'a str, String> {
        std::str::from_utf8(self.bytes()).map_err(|_| BAD.to_string())
    }
}

const BAD: &str = "The list of files can't be read.";

/// The fields of a message, in their order: the number of each and its value.
pub struct Fields<'a>(pub &'a [u8]);

impl<'a> Fields<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn number(&mut self) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..70).step_by(7) {
            let b = self.byte()?;
            let bits = u64::from(b & 0x7f);
            // the tenth byte has room for one bit
            if shift == 63 && bits > 1 {
                return None;
            }
            out |= bits << shift;
            if b & 0x80 == 0 {
                return Some(out);
            }
        }
        None
    }

    fn take(&mut self, len: u64) -> Option<&'a [u8]> {
        let len = usize::try_from(len).ok()?;
        let (out, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(out)
    }

    fn field(&mut self) -> Option<(u64, Value<'a>)> {
        let key = self.number()?;
        let value = match key & 7 {
            0 => Value::Number(self.number()?),
            1 => Value::Bytes(self.take(8)?),
            2 => {
                let len = self.number()?;
                Value::Bytes(self.take(len)?)
            }
            5 => Value::Bytes(self.take(4)?),
            _ => return None,
        };
        Some((key >> 3, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = Result<(u64, Value<'a>), String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let field = self.field().ok_or_else(|| BAD.to_string());
        if field.is_err() {
            self.0 = &[];
        }
        Some(field)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_come_in_their_order() {
        // 1: "ab", 3: 300, 9 (fixed 32), 10 (fixed 64)
        let m = [
            0x0a, 2, b'a', b'b', 0x18, 0xac, 2, 0x4d, 1, 2, 3, 4, 0x51, 1, 2, 3, 4, 5, 6, 7, 8,
        ];
        let all: Vec<_> = Fields(&m).collect::<Result<_, _>>().unwrap();
        assert_eq!(all[0].0, 1);
        assert_eq!(all[0].1.text().unwrap(), "ab");
        assert_eq!(all[1], (3, Value::Number(300)));
        assert_eq!(all[2], (9, Value::Bytes(&[1, 2, 3, 4])));
        assert_eq!(all[3].0, 10);
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn what_is_cut_short_is_an_error_and_ends_it() {
        for m in [
            &[0x0a, 5, b'a'][..],
            &[0x18, 0x80],
            &[0x18],
            &[0x0b, 1],
            &[
                0x0a, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1,
            ],
            &[
                0x18, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
            ],
        ] {
            let all: Vec<_> = Fields(m).collect();
            assert_eq!(all.len(), 1, "{m:?}");
            assert!(all[0].is_err(), "{m:?}");
        }
    }
}
