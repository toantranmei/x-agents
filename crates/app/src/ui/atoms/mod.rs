//! Mảnh nhỏ nhất. Không biết gì về dự án hay terminal, trừ huy hiệu agent.

pub mod area;
pub mod button;
pub mod code;
pub mod edit;
pub mod icon;
pub mod input;
pub mod mark;
pub mod surface;
pub mod text;

pub use area::TextArea;
pub use button::{
    Hint, button, button_if, check_box, chip, icon_button, quiet_icon_button, swatch, toggle_button,
};
pub use code::{Looks, back, ink_color, looks_of};
pub use icon::{glyph, logo};
pub use input::TextInput;
pub use mark::{agent_mark, badge, corner_dot, dot};
pub use surface::{card, field_frame, floating, selectable, sheet};
pub use text::{error, note, section, strong};
