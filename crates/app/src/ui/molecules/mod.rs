//! Vài atom ghép lại cho một việc. Chỉ nhận dữ liệu đã sẵn sàng để hiện;
//! bấm vào thì làm gì là do organism gắn thêm.

mod agent_row;
mod bar;
mod bot;
mod change_mark;
mod coming;
mod drag;
mod field;
mod find;
mod jump_row;
mod load_row;
mod meter;
mod nav_row;
mod option_card;
mod place;
mod prose;
mod quota;
mod row;
mod setting;
mod signal;
mod size_row;
mod tab;
mod talk;
mod theme_card;
mod tree_row;

pub use agent_row::{AgentLine, agent_children, agent_row, more_children, state_mark, state_word};
pub use bar::{notice_card, status_item};
pub use bot::{FACES, TINTS, bot_face, bot_row, face, pill, small_picture};
pub use change_mark::change_mark;
pub use coming::{coming_card, coming_line, so_far};
pub use drag::{Ghost, NoGhost, drop_mark, grab_line, pane_grip};
pub use field::{field, search_box};
pub use find::find_bar;
pub use jump_row::{jump_height, jump_row};
pub use load_row::{clean_card, fold_mark, load_cells, load_head, load_row, memory_bar, page_tab, port_chip};
pub use meter::{fact_row, group_name, share_row, stacked_bar, stat};
pub use nav_row::nav_row;
pub use option_card::{action_row, option_card};
pub use place::{Look, machine_header, machine_tag, place_card, project_header};
pub use prose::{CodeInks, Prose, Touch, part, unpart};
pub use quota::{Span, quota, quota_line};
pub use row::{choice_row, menu_row};
pub use setting::{pair_row, segmented, setting_group, setting_line, setting_row, titled};
pub use signal::{signal_card, signal_mark};
pub use size_row::{size_row, usage_bar};
pub use tab::tab_item;
pub use talk::{
    OnClick, composer_frame, context_ring, diff_box, diff_count, does_icon, file_name, fold_line, opened,
    option_row, step_line, talk_column, talk_note, tool_line, user_bubble,
};
pub use theme_card::{theme_banner, theme_card};
pub use tree_row::{tree_input, tree_row};
