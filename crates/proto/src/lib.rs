//! golem-proto: every packet of Minecraft 26.1.2 / 26.2 / 26.3 (protocols 775–777).
//!
//! * [`sb`] — serverbound packets: byte-exact `encode`, plus `decode` for diffing recordings.
//! * [`cb`] — clientbound packets: `decode` (strict: a frame must be consumed exactly), and
//!   `encode` for almost all of them.
//! * [`codec`] — the `StreamCodec`-like building blocks; [`types`] — shared nested values.
//!
//! A *frame* is what the framing layer yields: varint packet id followed by the body.

pub mod codec;
pub mod types;
pub mod item;
pub mod sb;
pub mod cb;
pub mod gen;
pub mod samples;
pub mod audit;

pub use codec::{Either, Holder, HolderSet, C};
pub use golem::version::Version;
pub use golem::wire::{BlockPos, Rd, Res, WireError, Wr};
pub use cb::{decode_clientbound, Clientbound};
pub use sb::{decode_serverbound, Serverbound};

/// Connection protocol state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Handshake,
    Status,
    Login,
    Configuration,
    Play,
}

/// Defines the per-state packet enum with id dispatch in both directions.
/// Variant names must match the generated id enum (`golem::version::SbPlay` etc.), so a
/// packet missing here is a compile error.
#[macro_export]
macro_rules! dispatch {
    ($(#[$m:meta])* $ename:ident $(<$lt:lifetime>)?, $ids:ident { $($var:ident($ty:ty)),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        pub enum $ename $(<$lt>)? { $($var($ty)),* }
        impl $(<$lt>)? $ename $(<$lt>)? {
            pub fn kind(&self) -> $ids {
                match self { $(Self::$var(_) => $ids::$var),* }
            }
            /// Decode a frame (varint id + body). Fails unless the body is consumed exactly.
            pub fn decode(v: ::golem::version::Version, frame: &$($lt)? [u8]) -> ::golem::wire::Res<Self> {
                let mut r = ::golem::wire::Rd::new(frame);
                let id = r.varint()?;
                let kind = $ids::from_id(v.idx(), id)
                    .ok_or_else(|| ::golem::wire::WireError::BadOwned(format!("unknown {} packet id {id:#x}", stringify!($ids))))?;
                Self::decode_body(kind, v, &mut r)
            }
            /// Decode the body of a packet whose kind is already known.
            pub fn decode_body(kind: $ids, v: ::golem::version::Version, r: &mut ::golem::wire::Rd<$($lt)?>) -> ::golem::wire::Res<Self> {
                let p = match kind { $($ids::$var => Self::$var(<$ty>::dec(r, v)?)),* };
                if r.remaining() != 0 {
                    return Err(::golem::wire::WireError::BadOwned(format!(
                        "{}: {} trailing bytes", kind.name(), r.remaining()
                    )));
                }
                Ok(p)
            }
            /// Append varint id + body. Errors if the packet does not exist in `v`.
            pub fn encode(&self, v: ::golem::version::Version, w: &mut ::golem::wire::Wr) -> ::golem::wire::Res<()> {
                let kind = self.kind();
                let id = kind.id(v.idx())
                    .ok_or_else(|| ::golem::wire::WireError::BadOwned(format!("{} does not exist in {}", kind.name(), v.name())))?;
                w.varint(id);
                match self { $(Self::$var(p) => <$ty>::enc(p, w, v)),* }
                Ok(())
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cb::chunk::{ceil_log2, PaletteLayout, Sections};
    use crate::codec::C;
    use crate::types::{LpVec3, Vec3};

    #[test]
    fn lpvec3_zero_and_roundtrip() {
        let v = Version::V26_2;
        let mut w = Wr::new();
        LpVec3::enc(&Vec3::ZERO, &mut w, v);
        assert_eq!(w.buf, [0]);
        for (x, y, z) in [(0.5, -1.0, 0.25), (3.9, 0.0, -3.9), (100.0, 2.0, -50.0), (1e-3, 0.0, 0.0)] {
            let mut w = Wr::new();
            LpVec3::enc(&Vec3::new(x, y, z), &mut w, v);
            let got = LpVec3::dec(&mut Rd::new(&w.buf), v).unwrap();
            let scale = f64::max(f64::max(x.abs(), y.abs()), z.abs()).ceil();
            let tol = scale * 2.0 / 32766.0;
            assert!((got.x - x).abs() <= tol && (got.y - y).abs() <= tol && (got.z - z).abs() <= tol, "{got:?} vs {x},{y},{z}");
        }
    }

    #[test]
    fn player_action_ids_shift_in_26_3() {
        use crate::sb::PlayerActionKind as K;
        assert_eq!(K::AbortDestroyBlock.id(Version::V26_2), Some(1));
        assert_eq!(K::AbortDestroyBlock.id(Version::V26_3), Some(2));
        assert_eq!(K::ChangeDestroyDirection.id(Version::V26_1), None);
        assert_eq!(K::Stab.id(Version::V26_2), Some(7));
        assert_eq!(K::Stab.id(Version::V26_3), Some(8));
        for v in Version::ALL {
            for id in 0..9 {
                if let Some(k) = K::from_id(v, id) {
                    assert_eq!(k.id(v), Some(id));
                }
            }
        }
    }

    #[test]
    fn palette_bits() {
        assert_eq!(ceil_log2(1), 0);
        assert_eq!(ceil_log2(2), 1);
        assert_eq!(ceil_log2(65), 7);
        assert_eq!(PaletteLayout::vanilla(Version::V26_2, 66).block_state_bits, 15);
        assert_eq!(PaletteLayout::vanilla(Version::V26_3, 67).block_state_bits, 16);
    }

    #[test]
    fn sample_sections_walk_exactly() {
        for v in Version::ALL {
            let mut w = Wr::new();
            crate::samples::sample_sections(&mut w, v);
            let mut it = Sections::new(&w.buf, PaletteLayout::vanilla(v, 66));
            let mut n = 0;
            let mut out = [0i32; 4096];
            for s in it.by_ref() {
                let s = s.unwrap();
                s.states.unpack(&mut out);
                assert_eq!(out[5], s.states.get(5));
                assert_eq!(out[4095], s.states.get(4095));
                s.biomes.unpack(&mut out[..64]);
                assert_eq!(out[63], s.biomes.get(63));
                n += 1;
            }
            assert_eq!((n, it.remaining()), (24, 0));
        }
    }

    #[test]
    fn unknown_packet_id_and_trailing_bytes_are_errors() {
        assert!(decode_serverbound(State::Play, Version::V26_2, &[0x7f]).is_err());
        // keep_alive (clientbound play) with one extra byte
        let id = golem::version::CbPlay::KeepAlive.id(1).unwrap() as u8;
        let mut frame = vec![id, 0, 0, 0, 0, 0, 0, 0, 9];
        assert!(decode_clientbound(State::Play, Version::V26_2, &frame).is_ok());
        frame.push(0);
        assert!(decode_clientbound(State::Play, Version::V26_2, &frame).is_err());
    }
}
