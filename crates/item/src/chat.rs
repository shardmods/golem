//! Small chat-adjacent network types that carry text: `NumberFormat` (scoreboards) and
//! `ChatType.Bound` (player chat).

use crate::kind_gen::NumberFormatKind;
use crate::net::{Holder, Wire};
use crate::text::Text;
use crate::wire_struct;
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{Rd, Res, WireError, Wr};

/// `NumberFormat`
#[derive(Clone, Debug, PartialEq)]
pub enum NumberFormat {
    Blank,
    /// A `Style` in NBT form (`Style.Serializer.TRUSTED_STREAM_CODEC`).
    Styled(Tag),
    Fixed(Text),
}

impl Wire for NumberFormat {
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let id = r.varint()?;
        Ok(match NumberFormatKind::from_id(v, id).ok_or(WireError::Bad("unknown number format type"))? {
            NumberFormatKind::Blank => NumberFormat::Blank,
            NumberFormatKind::Styled => NumberFormat::Styled(Tag::dec(r, v)?),
            NumberFormatKind::Fixed => NumberFormat::Fixed(Text::dec(r, v)?),
        })
    }
    fn enc(&self, w: &mut Wr, v: Version) {
        let id = |k: NumberFormatKind| k.id(v).unwrap_or(-1);
        match self {
            NumberFormat::Blank => w.varint(id(NumberFormatKind::Blank)),
            NumberFormat::Styled(s) => {
                w.varint(id(NumberFormatKind::Styled));
                s.enc(w, v)
            }
            NumberFormat::Fixed(t) => {
                w.varint(id(NumberFormatKind::Fixed));
                t.enc(w, v)
            }
        }
    }
}

wire_struct! {
    /// `ChatTypeDecoration`
    pub struct ChatTypeDecoration {
        pub translation_key: String,
        /// `ChatTypeDecoration.Parameter` ids (0 sender, 1 target, 2 content).
        pub parameters: Vec<i32>,
        /// `Style` in NBT form.
        pub style: Tag,
    }
}

wire_struct! {
    /// `ChatType` (direct form).
    pub struct ChatType {
        pub chat: ChatTypeDecoration,
        pub narration: ChatTypeDecoration,
    }
}

wire_struct! {
    /// `ChatType.Bound`
    pub struct ChatTypeBound {
        pub chat_type: Holder<ChatType>,
        pub name: Text,
        pub target_name: Option<Text>,
    }
}
