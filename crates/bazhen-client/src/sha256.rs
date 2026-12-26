//! SHA-256 (FIPS 180-4). It names the short directory the daemon's socket moves to when the usual
//! path is too long, and it is the build's identity: install names an installed holder by its
//! digest and `holds` refuses a holder build whose bytes no longer match, so it must stay a
//! cryptographic hash.

const K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

const H0: [u32; 8] = [
    0x6a09_e667,
    0xbb67_ae85,
    0x3c6e_f372,
    0xa54f_f53a,
    0x510e_527f,
    0x9b05_688c,
    0x1f83_d9ab,
    0x5be0_cd19,
];

/// A digest taking its input in pieces, so a file is hashed as it streams past and never held.
#[derive(Clone)]
pub struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    filled: usize,
    len: u64,
}

/// How much it has taken alone: its block holds the input's last bytes, which may be a preset's
/// prompt or a token.
impl std::fmt::Debug for Sha256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sha256")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: H0,
            block: [0; 64],
            filled: 0,
            len: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.len = self
            .len
            .wrapping_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
        let mut data = data;
        if self.filled > 0 {
            let (head, tail) = data
                .split_at_checked(64 - self.filled)
                .unwrap_or((data, &[]));
            if let Some(room) = self.block.get_mut(self.filled..self.filled + head.len()) {
                room.copy_from_slice(head);
            }
            self.filled += head.len();
            if self.filled < 64 {
                return;
            }
            compress(&mut self.state, &self.block);
            self.filled = 0;
            data = tail;
        }
        let (blocks, rest) = data.as_chunks::<64>();
        for block in blocks {
            compress(&mut self.state, block);
        }
        if let Some(room) = self.block.get_mut(..rest.len()) {
            room.copy_from_slice(rest);
        }
        self.filled = rest.len();
    }

    /// The digest of everything `update` was given.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.len.wrapping_mul(8);
        let mut block = self.block;
        if let Some(tail) = block.get_mut(self.filled..) {
            tail.fill(0);
            if let Some(first) = tail.first_mut() {
                *first = 0x80;
            }
        }
        if self.filled >= 56 {
            compress(&mut self.state, &block);
            block = [0; 64];
        }
        if let Some(end) = block.get_mut(56..) {
            end.copy_from_slice(&bits.to_be_bytes());
        }
        compress(&mut self.state, &block);
        let mut out = [0; 32];
        for (word, chunk) in self.state.iter().zip(out.as_chunks_mut::<4>().0) {
            *chunk = word.to_be_bytes();
        }
        out
    }
}

/// The digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finish()
}

/// `bytes` as lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    let digit = |n: u8| char::from_digit(u32::from(n), 16).unwrap_or('0');
    bytes
        .iter()
        .flat_map(|&b| [digit(b >> 4), digit(b & 0x0f)])
        .collect()
}

fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (word, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for t in 16..64 {
        let at = |i: usize| w.get(i).copied().unwrap_or(0);
        let (w15, w2) = (at(t - 15), at(t - 2));
        let s0 = w15.rotate_right(7) ^ w15.rotate_right(18) ^ (w15 >> 3);
        let s1 = w2.rotate_right(17) ^ w2.rotate_right(19) ^ (w2 >> 10);
        let next = at(t - 16)
            .wrapping_add(s0)
            .wrapping_add(at(t - 7))
            .wrapping_add(s1);
        if let Some(slot) = w.get_mut(t) {
            *slot = next;
        }
    }
    let [
        mut va,
        mut vb,
        mut vc,
        mut vd,
        mut ve,
        mut vf,
        mut vg,
        mut vh,
    ] = *state;
    for (k, wt) in K.iter().zip(w.iter()) {
        let s1 = ve.rotate_right(6) ^ ve.rotate_right(11) ^ ve.rotate_right(25);
        let ch = (ve & vf) ^ (!ve & vg);
        let t1 = vh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(*k)
            .wrapping_add(*wt);
        let s0 = va.rotate_right(2) ^ va.rotate_right(13) ^ va.rotate_right(22);
        let maj = (va & vb) ^ (va & vc) ^ (vb & vc);
        let t2 = s0.wrapping_add(maj);
        vh = vg;
        vg = vf;
        vf = ve;
        ve = vd.wrapping_add(t1);
        vd = vc;
        vc = vb;
        vb = va;
        va = t1.wrapping_add(t2);
    }
    for (slot, add) in state.iter_mut().zip([va, vb, vc, vd, ve, vf, vg, vh]) {
        *slot = slot.wrapping_add(add);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_under_way_shows_how_much_it_took_but_never_a_byte() {
        let mut hasher = Sha256::new();
        hasher.update(b"TOKEN=s3cret");
        for shown in [format!("{hasher:?}"), format!("{hasher:#?}")] {
            assert!(!shown.contains("s3cret"), "{shown}");
            let squashed: String = shown.split_whitespace().collect();
            assert!(!squashed.contains("115,51,99,114,101,116"), "{shown}");
            assert!(squashed.contains("len:12"), "{shown}");
        }
    }

    fn digest(data: &[u8]) -> String {
        hex(&sha256(data))
    }

    /// The one-shot digest as it was before streaming: the whole input copied and padded.
    fn reference(data: &[u8]) -> [u8; 32] {
        let mut padded = data.to_vec();
        padded.push(0x80);
        while padded.len() % 64 != 56 {
            padded.push(0);
        }
        padded.extend_from_slice(&(u64::try_from(data.len()).unwrap() * 8).to_be_bytes());
        let mut state = H0;
        for block in padded.as_chunks::<64>().0 {
            compress(&mut state, block);
        }
        let mut out = [0; 32];
        for (word, chunk) in state.iter().zip(out.as_chunks_mut::<4>().0) {
            *chunk = word.to_be_bytes();
        }
        out
    }

    fn input(len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| u8::try_from((i * 31 + i / 7) % 256).unwrap())
            .collect()
    }

    fn streamed(data: &[u8], piece: usize) -> [u8; 32] {
        let mut hasher = Sha256::new();
        for part in data.chunks(piece) {
            hasher.update(part);
        }
        hasher.finish()
    }

    #[test]
    fn streams_to_the_digest_the_whole_input_gives_at_every_length_around_a_block() {
        let lengths = (0..=200).chain([255, 256, 257, 1000, 4096, 65_535, 65_536, 65_537]);
        let mismatched: Vec<_> = lengths
            .flat_map(|len| {
                let data = input(len);
                [1, 3, 55, 56, 63, 64, 65, 1000]
                    .into_iter()
                    .filter(move |&piece| streamed(&data, piece) != reference(&data))
                    .map(move |piece| (len, piece))
            })
            .collect();
        assert_eq!(mismatched, vec![]);
    }

    #[test]
    fn one_shot_equals_the_whole_input_digest_at_every_length_around_a_block() {
        let mismatched: Vec<_> = (0..=200)
            .filter(|&len| sha256(&input(len)) != reference(&input(len)))
            .collect();
        assert_eq!(mismatched, vec![]);
    }

    #[test]
    fn an_empty_update_changes_nothing_at_any_point() {
        let data = input(130);
        let mut hasher = Sha256::new();
        hasher.update(&[]);
        hasher.update(data.get(..70).unwrap());
        hasher.update(&[]);
        hasher.update(data.get(70..).unwrap());
        hasher.update(&[]);
        assert_eq!(hasher.finish(), reference(&data));
    }

    #[test]
    fn matches_the_standards_test_vectors() {
        assert_eq!(
            digest(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            digest(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }
}
