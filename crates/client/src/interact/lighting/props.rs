//! What the light engine reads from a block state: `getLightEmission`, `getLightDampening`,
//! `useShapeForLightOcclusion`, `LightEngine.isEmptyShape` and the face occlusion shapes
//! (`LightEngine.getOcclusionShape(state, direction)`), with `Shapes.faceShapeOccludes` between two
//! face shapes as a table dumped from the real game (`lightface` / `lightocc` in
//! `data/state_facts_<ver>.txt`, GenStateFacts).

use crate::interact::world::state_facts;
use golem::data::{self, StateFlags};
use golem::version::Version;
use std::sync::OnceLock;

#[derive(Clone, Copy, Default)]
pub struct LightState {
    pub emission: u8,
    pub dampening: u8,
    pub use_shape: bool,
    /// `LightEngine.isEmptyShape`: `!canOcclude() || !useShapeForLightOcclusion()`
    pub empty_shape: bool,
    pub is_air: bool,
    /// `getFaceOcclusionShape(direction)` face ids by direction ordinal (0 = empty).
    pub faces: [u16; 6],
}

pub struct LightProps {
    pub states: Vec<LightState>,
    /// `faceShapeOccludes(a, b)` = `occ[a * faces + b]`
    occ: Vec<bool>,
    faces: usize,
    pub air: u16,
    pub bedrock: u16,
}

impl LightProps {
    pub fn get(v: Version) -> &'static LightProps {
        static TABLES: [OnceLock<LightProps>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
        TABLES[v.idx()].get_or_init(|| LightProps::build(v))
    }

    fn build(v: Version) -> LightProps {
        let d = data::get(v);
        let mut states: Vec<LightState> = d
            .states()
            .iter()
            .map(|s| {
                let use_shape = s.flags.has(StateFlags::USE_SHAPE_FOR_LIGHT_OCCLUSION);
                LightState {
                    emission: s.light_emission,
                    dampening: s.light_dampening,
                    use_shape,
                    empty_shape: !s.flags.has(StateFlags::CAN_OCCLUDE) || !use_shape,
                    is_air: s.flags.has(StateFlags::AIR),
                    faces: [0; 6],
                }
            })
            .collect();
        let mut rows: Vec<(usize, &str)> = Vec::new();
        for l in state_facts(v).lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            match f.first() {
                Some(&"lightface") => {
                    let st = &mut states[f[1].parse::<usize>().unwrap()];
                    assert!(!st.empty_shape, "lightface for a state that is an empty light shape");
                    for i in 0..6 {
                        st.faces[i] = f[2 + i].parse().unwrap();
                    }
                }
                Some(&"lightocc") => rows.push((f[1].parse().unwrap(), f[2])),
                _ => {}
            }
        }
        let faces = rows.len();
        assert!(faces >= 2, "state_facts has no lightocc table (regenerate with GenStateFacts)");
        let mut occ = vec![false; faces * faces];
        for (a, hex) in rows {
            for (i, c) in hex.chars().enumerate() {
                let nib = c.to_digit(16).unwrap();
                for k in 0..4 {
                    let b = i * 4 + k;
                    if b < faces && nib & (1 << k) != 0 {
                        occ[a * faces + b] = true;
                    }
                }
            }
        }
        LightProps {
            states,
            occ,
            faces,
            air: d.default_state("minecraft:air").unwrap() as u16,
            bedrock: d.default_state("minecraft:bedrock").unwrap() as u16,
        }
    }

    #[inline]
    pub fn state(&self, s: u16) -> &LightState {
        &self.states[s as usize]
    }

    /// `LightEngine.hasDifferentLightProperties(oldState, newState)`
    pub fn has_different_light_properties(&self, old: u16, new: u16) -> bool {
        if new == old {
            return false;
        }
        let (o, n) = (self.state(old), self.state(new));
        n.dampening != o.dampening || n.emission != o.emission || n.use_shape || o.use_shape
    }

    /// `LightEngine.getOcclusionShape(state, direction)` as a face id.
    #[inline]
    pub fn occlusion_face(&self, s: u16, dir: usize) -> u16 {
        let st = self.state(s);
        if st.empty_shape {
            0
        } else {
            st.faces[dir]
        }
    }

    /// `Shapes.faceShapeOccludes(a, b)`
    #[inline]
    pub fn face_shape_occludes(&self, a: u16, b: u16) -> bool {
        self.occ[a as usize * self.faces + b as usize]
    }

    /// `LightEngine.shapeOccludes(fromState, toState, direction)`
    #[inline]
    pub fn shape_occludes(&self, from: u16, to: u16, dir: usize) -> bool {
        self.face_shape_occludes(self.occlusion_face(from, dir), self.occlusion_face(to, dir ^ 1))
    }

    /// `LightEngine.getOpacity(state)`
    #[inline]
    pub fn opacity(&self, s: u16) -> i32 {
        (self.state(s).dampening as i32).max(1)
    }
}
