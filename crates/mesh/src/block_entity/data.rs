// Static numeric model data, split by family to keep each source small.
mod containers;
mod fixtures;
mod heads;
mod statue_running;
mod statue_sitting;
mod statue_standing;
mod statue_star;

pub(super) use containers::{POT_BASE, POT_SIDES, SHULKER};
pub(super) use fixtures::{BANNER, BANNER_FLAG, BELL, BOOK, WALL_BANNER, WALL_BANNER_FLAG};
pub(super) use heads::{CREEPER, DRAGON, PIGLIN, PLAYER, SKELETON, ZOMBIE};
pub(super) use statue_running::STATUE_RUNNING;
pub(super) use statue_sitting::STATUE_SITTING;
pub(super) use statue_standing::STATUE;
pub(super) use statue_star::STATUE_STAR;
