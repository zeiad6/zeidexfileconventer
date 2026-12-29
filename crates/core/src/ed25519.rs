//! Ed25519 signature verification (RFC 8032), std only.
//!
//! This is a standalone verifier tested in isolation; no production update or CLI path calls it
//! and no release signing keys are compiled into the binary. Keeping verification
//! dependency-free preserves the zero-dependency core, but a SHA-256 digest in an update
//! manifest still proves only that the bytes match the manifest, not who wrote it, until a real
//! publisher key is added and wired into verification.

/// Refuse signatures whose S scalar is not canonical, as RFC 8032 requires.
const L: [u8; 32] = [
    0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
];

const P_BYTES: [u8; 32] = [
    0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

/// p - 2, little endian: the exponent for inversion in GF(p).
const EXP_P_MINUS_2: [u8; 32] = [
    0xeb, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
];

/// (p - 5) / 8, little endian: RFC 8032's square root exponent for decompression.
const EXP_P5_8: [u8; 32] = [
    0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x0f,
];

/// Twisted Edwards curve constant d = -121665 / 121666 mod p.
const D_BYTES: [u8; 32] = [
    0xa3, 0x78, 0x59, 0x13, 0xca, 0x4d, 0xeb, 0x75, 0xab, 0xd8, 0x41, 0x41, 0x4d, 0x0a, 0x70, 0x00, 0x98, 0xe8, 0x79,
    0x77, 0x79, 0x40, 0xc7, 0x8c, 0x73, 0xfe, 0x6f, 0x2b, 0xee, 0x6c, 0x03, 0x52,
];
/// 2d mod p.
const D2_BYTES: [u8; 32] = [
    0x59, 0xf1, 0xb2, 0x26, 0x94, 0x9b, 0xd6, 0xeb, 0x56, 0xb1, 0x83, 0x82, 0x9a, 0x14, 0xe0, 0x00, 0x30, 0xd1, 0xf3,
    0xee, 0xf2, 0x80, 0x8e, 0x19, 0xe7, 0xfc, 0xdf, 0x56, 0xdc, 0xd9, 0x06, 0x24,
];
/// sqrt(-1) mod p = 2^((p-1)/4).
const SQRT_M1_BYTES: [u8; 32] = [
    0xb0, 0xa0, 0x0e, 0x4a, 0x27, 0x1b, 0xee, 0xc4, 0x78, 0xe4, 0x2f, 0xad, 0x06, 0x18, 0x43, 0x2f, 0xa7, 0xd7, 0xfb,
    0x3d, 0x99, 0x00, 0x4d, 0x2b, 0x0b, 0xdf, 0xc1, 0x4f, 0x80, 0x24, 0x83, 0x2b,
];
/// Base point x and y coordinates.
const BASE_X_BYTES: [u8; 32] = [
    0x1a, 0xd5, 0x25, 0x8f, 0x60, 0x2d, 0x56, 0xc9, 0xb2, 0xa7, 0x25, 0x95, 0x60, 0xc7, 0x2c, 0x69, 0x5c, 0xdc, 0xd6,
    0xfd, 0x31, 0xe2, 0xa4, 0xc0, 0xfe, 0x53, 0x6e, 0xcd, 0xd3, 0x36, 0x69, 0x21,
];
const BASE_Y_BYTES: [u8; 32] = [
    0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
    0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];

const MASK: u64 = (1 << 51) - 1;

/// Field element modulo 2^255 - 19 in five 51-bit limbs.
#[derive(Clone, Copy)]
struct Fe([u64; 5]);

fn carry(mut h: [u64; 5]) -> Fe {
    for _ in 0..3 {
        let mut c = h[0] >> 51;
        h[0] &= MASK;
        h[1] += c;
        c = h[1] >> 51;
        h[1] &= MASK;
        h[2] += c;
        c = h[2] >> 51;
        h[2] &= MASK;
        h[3] += c;
        c = h[3] >> 51;
        h[3] &= MASK;
        h[4] += c;
        c = h[4] >> 51;
        h[4] &= MASK;
        h[0] += c * 19;
    }
    Fe(h)
}

impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    fn from_bytes(bytes: &[u8; 32]) -> Fe {
        let w = [
            u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
            u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
            u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
            u64::from_le_bytes(bytes[24..32].try_into().unwrap()),
        ];
        let h0 = w[0] & MASK;
        let h1 = ((w[0] >> 51) | (w[1] << 13)) & MASK;
        let h2 = ((w[1] >> 38) | (w[2] << 26)) & MASK;
        let h3 = ((w[2] >> 25) | (w[3] << 39)) & MASK;
        let h4 = (w[3] >> 12) & MASK;
        Fe([h0, h1, h2, h3, h4])
    }

    fn to_bytes(self) -> [u8; 32] {
        let h = carry(self.0).0;
        // Canonical reduction: subtract p once if h >= p.
        let p = [MASK - 18, MASK, MASK, MASK, MASK];
        let ge_p = {
            let mut i = 4;
            loop {
                if h[i] != p[i] {
                    break h[i] > p[i];
                }
                if i == 0 {
                    break true;
                }
                i -= 1;
            }
        };
        let h = if ge_p {
            let mut out = [0u64; 5];
            let mut borrow = 0i128;
            for i in 0..5 {
                let v = h[i] as i128 - p[i] as i128 - borrow;
                if v < 0 {
                    out[i] = (v + (1i128 << 51)) as u64;
                    borrow = 1;
                } else {
                    out[i] = v as u64;
                    borrow = 0;
                }
            }
            out
        } else {
            h
        };
        let words = [
            h[0] | (h[1] << 51),
            (h[1] >> 13) | (h[2] << 38),
            (h[2] >> 26) | (h[3] << 25),
            (h[3] >> 39) | (h[4] << 12),
        ];
        let mut out = [0u8; 32];
        for (i, w) in words.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    fn add(self, rhs: Fe) -> Fe {
        carry([
            self.0[0] + rhs.0[0],
            self.0[1] + rhs.0[1],
            self.0[2] + rhs.0[2],
            self.0[3] + rhs.0[3],
            self.0[4] + rhs.0[4],
        ])
    }

    fn sub(self, rhs: Fe) -> Fe {
        let two_p = [2 * MASK - 36, 2 * MASK, 2 * MASK, 2 * MASK, 2 * MASK];
        carry([
            self.0[0] + two_p[0] - rhs.0[0],
            self.0[1] + two_p[1] - rhs.0[1],
            self.0[2] + two_p[2] - rhs.0[2],
            self.0[3] + two_p[3] - rhs.0[3],
            self.0[4] + two_p[4] - rhs.0[4],
        ])
    }

    fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

    fn mul(self, rhs: Fe) -> Fe {
        let a = self.0;
        let b = rhs.0;
        let mut t = [0u128; 5];
        t[0] = a[0] as u128 * b[0] as u128
            + 19 * (a[1] as u128 * b[4] as u128
                + a[2] as u128 * b[3] as u128
                + a[3] as u128 * b[2] as u128
                + a[4] as u128 * b[1] as u128);
        t[1] = a[0] as u128 * b[1] as u128
            + a[1] as u128 * b[0] as u128
            + 19 * (a[2] as u128 * b[4] as u128 + a[3] as u128 * b[3] as u128 + a[4] as u128 * b[2] as u128);
        t[2] = a[0] as u128 * b[2] as u128
            + a[1] as u128 * b[1] as u128
            + a[2] as u128 * b[0] as u128
            + 19 * (a[3] as u128 * b[4] as u128 + a[4] as u128 * b[3] as u128);
        t[3] = a[0] as u128 * b[3] as u128
            + a[1] as u128 * b[2] as u128
            + a[2] as u128 * b[1] as u128
            + a[3] as u128 * b[0] as u128
            + 19 * (a[4] as u128 * b[4] as u128);
        t[4] = a[0] as u128 * b[4] as u128
            + a[1] as u128 * b[3] as u128
            + a[2] as u128 * b[2] as u128
            + a[3] as u128 * b[1] as u128
            + a[4] as u128 * b[0] as u128;

        let mut out = [0u64; 5];
        for i in 0..4 {
            t[i + 1] += t[i] >> 51;
            out[i] = (t[i] & MASK as u128) as u64;
        }
        let c4 = t[4] >> 51;
        out[4] = (t[4] & MASK as u128) as u64;
        let wrapped = out[0] + (c4 as u64) * 19;
        out[0] = wrapped & MASK;
        out[1] += wrapped >> 51;
        carry(out)
    }

    fn square(self) -> Fe {
        self.mul(self)
    }

    fn pow(self, exp: &[u8; 32]) -> Fe {
        let mut result = Fe::ONE;
        for byte in exp.iter().rev() {
            for bit in (0..8).rev() {
                result = result.square();
                if (byte >> bit) & 1 == 1 {
                    result = result.mul(self);
                }
            }
        }
        result
    }

    fn invert(self) -> Fe {
        self.pow(&EXP_P_MINUS_2)
    }

    fn is_negative(self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }
}

/// Extended Edwards coordinates (X:Y:Z:T) with x = X/Z, y = Y/Z, xy = T/Z.
#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    fn identity() -> Point {
        Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO }
    }

    fn base() -> Point {
        let x = Fe::from_bytes(&BASE_X_BYTES);
        let y = Fe::from_bytes(&BASE_Y_BYTES);
        Point { x, y, z: Fe::ONE, t: x.mul(y) }
    }

    fn neg(self) -> Point {
        Point { x: self.x.neg(), y: self.y, z: self.z, t: self.t.neg() }
    }

    /// Complete unified addition for a = -1 twisted Edwards curves (also valid for doubling).
    fn add(self, rhs: Point) -> Point {
        let d2 = Fe::from_bytes(&D2_BYTES);
        let a = self.y.sub(self.x).mul(rhs.y.sub(rhs.x));
        let b = self.y.add(self.x).mul(rhs.y.add(rhs.x));
        let c = self.t.mul(d2).mul(rhs.t);
        let d = self.z.mul(rhs.z).add(self.z.mul(rhs.z));
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    fn mul_scalar(self, scalar: &[u8; 32]) -> Point {
        let mut result = Point::identity();
        for i in (0..256).rev() {
            result = result.add(result);
            if (scalar[i / 8] >> (i % 8)) & 1 == 1 {
                result = result.add(self);
            }
        }
        result
    }

    fn pack(self) -> [u8; 32] {
        let zinv = self.z.invert();
        let x = self.x.mul(zinv);
        let y = self.y.mul(zinv);
        let mut out = y.to_bytes();
        if x.is_negative() {
            out[31] |= 0x80;
        }
        out
    }

    /// Decompresses a compressed Edwards point. Rejects non-canonical y and off-curve encodings.
    fn decompress(bytes: &[u8; 32]) -> Option<Point> {
        let sign = bytes[31] >> 7;
        let mut y_bytes = *bytes;
        y_bytes[31] &= 0x7f;
        if !lt_canonical(&y_bytes, &P_BYTES) {
            return None;
        }
        let y = Fe::from_bytes(&y_bytes);
        let y2 = y.square();
        let u = y2.sub(Fe::ONE);
        let v = y2.mul(Fe::from_bytes(&D_BYTES)).add(Fe::ONE);
        let v3 = v.square().mul(v);
        let v7 = v3.square().mul(v);
        let mut x = u.mul(v3).mul(u.mul(v7).pow(&EXP_P5_8));
        if v.mul(x.square()).to_bytes() != u.to_bytes() {
            x = x.mul(Fe::from_bytes(&SQRT_M1_BYTES));
            if v.mul(x.square()).to_bytes() != u.to_bytes() {
                return None;
            }
        }
        if x.to_bytes() == [0u8; 32] && sign == 1 {
            return None;
        }
        if x.is_negative() != (sign == 1) {
            x = x.neg();
        }
        Some(Point { x, y, z: Fe::ONE, t: x.mul(y) })
    }
}

/// Little-endian comparison `a < b` for equal-length byte strings.
fn lt_canonical(a: &[u8; 32], b: &[u8; 32]) -> bool {
    for i in (0..32).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

fn scalar_lt_l(s: &[u8; 32]) -> bool {
    lt_canonical(s, &L)
}

fn sub_l(r: &mut [u8; 32]) {
    let mut borrow = 0i16;
    for i in 0..32 {
        let v = r[i] as i16 - L[i] as i16 - borrow;
        if v < 0 {
            r[i] = (v + 256) as u8;
            borrow = 1;
        } else {
            r[i] = v as u8;
            borrow = 0;
        }
    }
}

/// Reduces a 64-byte little-endian SHA-512 output modulo the group order L.
fn scalar_from_hash(hash: &[u8; 64]) -> [u8; 32] {
    let mut r = [0u8; 32];
    for bit_idx in (0..512).rev() {
        let bit = (hash[bit_idx / 8] >> (bit_idx % 8)) & 1;
        let mut carry = bit;
        for byte in r.iter_mut() {
            let v = ((*byte as u16) << 1) | carry as u16;
            *byte = v as u8;
            carry = (v >> 8) as u8;
        }
        if !lt_canonical(&r, &L) {
            sub_l(&mut r);
        }
    }
    r
}

/// Verifies an Ed25519 signature over `message` for a 32-byte public key.
///
/// Returns `false` for malformed keys, malformed signatures, non-canonical scalars and any
/// mismatch; never panics on attacker-controlled bytes.
pub fn verify(public_key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    if public_key.len() != 32 || signature.len() != 64 {
        return false;
    }
    let mut pk = [0u8; 32];
    pk.copy_from_slice(public_key);
    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&signature[..32]);
    let mut s_bytes = [0u8; 32];
    s_bytes.copy_from_slice(&signature[32..]);
    if !scalar_lt_l(&s_bytes) {
        return false;
    }
    // RFC 8032: [S]B = R + [k]A. Rearranged: [S]B + [k](-A) = R.
    let Some(a) = Point::decompress(&pk) else { return false };
    let a_neg = a.neg();
    let k_hash = sha512(&[&r_bytes, &pk, message]);
    let k = scalar_from_hash(&k_hash);
    let sb = Point::base().mul_scalar(&s_bytes);
    let ka = a_neg.mul_scalar(&k);
    let check = sb.add(ka);
    check.pack() == r_bytes
}

// --- SHA-512 (FIPS 180-4), std only ---

const K512: [u64; 80] = [
    0x428a2f98d728ae22,
    0x7137449123ef65cd,
    0xb5c0fbcfec4d3b2f,
    0xe9b5dba58189dbbc,
    0x3956c25bf348b538,
    0x59f111f1b605d019,
    0x923f82a4af194f9b,
    0xab1c5ed5da6d8118,
    0xd807aa98a3030242,
    0x12835b0145706fbe,
    0x243185be4ee4b28c,
    0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f,
    0x80deb1fe3b1696b1,
    0x9bdc06a725c71235,
    0xc19bf174cf692694,
    0xe49b69c19ef14ad2,
    0xefbe4786384f25e3,
    0x0fc19dc68b8cd5b5,
    0x240ca1cc77ac9c65,
    0x2de92c6f592b0275,
    0x4a7484aa6ea6e483,
    0x5cb0a9dcbd41fbd4,
    0x76f988da831153b5,
    0x983e5152ee66dfab,
    0xa831c66d2db43210,
    0xb00327c898fb213f,
    0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2,
    0xd5a79147930aa725,
    0x06ca6351e003826f,
    0x142929670a0e6e70,
    0x27b70a8546d22ffc,
    0x2e1b21385c26c926,
    0x4d2c6dfc5ac42aed,
    0x53380d139d95b3df,
    0x650a73548baf63de,
    0x766a0abb3c77b2a8,
    0x81c2c92e47edaee6,
    0x92722c851482353b,
    0xa2bfe8a14cf10364,
    0xa81a664bbc423001,
    0xc24b8b70d0f89791,
    0xc76c51a30654be30,
    0xd192e819d6ef5218,
    0xd69906245565a910,
    0xf40e35855771202a,
    0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8,
    0x1e376c085141ab53,
    0x2748774cdf8eeb99,
    0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63,
    0x4ed8aa4ae3418acb,
    0x5b9cca4f7763e373,
    0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc,
    0x78a5636f43172f60,
    0x84c87814a1f0ab72,
    0x8cc702081a6439ec,
    0x90befffa23631e28,
    0xa4506cebde82bde9,
    0xbef9a3f7b2c67915,
    0xc67178f2e372532b,
    0xca273eceea26619c,
    0xd186b8c721c0c207,
    0xeada7dd6cde0eb1e,
    0xf57d4f7fee6ed178,
    0x06f067aa72176fba,
    0x0a637dc5a2c898a6,
    0x113f9804bef90dae,
    0x1b710b35131c471b,
    0x28db77f523047d84,
    0x32caab7b40c72493,
    0x3c9ebe0a15c9bebc,
    0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6,
    0x597f299cfc657e2a,
    0x5fcb6fab3ad6faec,
    0x6c44198c4a475817,
];

fn sha512_parts(parts: &[&[u8]]) -> [u8; 64] {
    let mut state: [u64; 8] = [
        0x6a09e667f3bcc908,
        0xbb67ae8584caa73b,
        0x3c6ef372fe94f82b,
        0xa54ff53a5f1d36f1,
        0x510e527fade682d1,
        0x9b05688c2b3e6c1f,
        0x1f83d9abfb41bd6b,
        0x5be0cd19137e2179,
    ];
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let mut data = Vec::with_capacity(total + 129);
    for p in parts {
        data.extend_from_slice(p);
    }
    let bits = (total as u128) * 8;
    data.push(0x80);
    while data.len() % 128 != 112 {
        data.push(0);
    }
    data.extend_from_slice(&bits.to_be_bytes());

    for block in data.chunks_exact(128) {
        let mut w = [0u64; 80];
        for i in 0..16 {
            w[i] = u64::from_be_bytes(block[i * 8..i * 8 + 8].try_into().unwrap());
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..80 {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ (!e & g);
            let t1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(K512[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0u8; 64];
    for (i, word) in state.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn sha512(parts: &[&[u8]]) -> [u8; 64] {
    sha512_parts(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        assert!(s.len() % 2 == 0);
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn sha512_known_vector() {
        let digest = sha512(&[b"abc"]);
        let expected = hex("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
        assert_eq!(digest.as_slice(), expected.as_slice());
    }

    #[test]
    fn rfc8032_vectors_verify() {
        let vectors = [
            (
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                "",
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                 5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            ),
            (
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                "72",
                "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                 085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            ),
            (
                "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
                "af82",
                "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
                 18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
            ),
        ];
        for (pk, msg, sig) in vectors {
            let pk = hex(&pk.replace(' ', ""));
            let msg = hex(msg);
            let sig = hex(&sig.replace(' ', ""));
            assert!(verify(&pk, &msg, &sig), "RFC 8032 vector rejected");
        }
    }

    #[test]
    fn rejects_tampered_messages_signatures_and_bad_scalars() {
        let pk = hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let sig = hex("e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b");
        assert!(verify(&pk, b"", &sig));
        assert!(!verify(&pk, b"x", &sig));

        let mut changed = sig.clone();
        changed[0] ^= 1;
        assert!(!verify(&pk, b"", &changed));

        // S >= L must be rejected even if the equation would otherwise not matter.
        let mut non_canonical = sig.clone();
        for b in non_canonical[32..].iter_mut() {
            *b = 0xff;
        }
        assert!(!verify(&pk, b"", &non_canonical));

        // Short/long inputs never panic.
        assert!(!verify(&pk[..31], b"", &sig));
        assert!(!verify(&pk, b"", &sig[..63]));
    }
}
