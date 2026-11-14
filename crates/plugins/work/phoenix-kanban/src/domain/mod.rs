//! Domain models for the Kanban board plugin.

pub mod board;
pub mod card;
pub mod column;
pub mod events;

pub use board::{BoardMetrics, KanbanBoard};
pub use card::{CardAttachment, CardPriority, CardStatus, HistoryEntry, KanbanCard, WorkSession};
pub use column::{default_columns, KanbanColumn};
pub use events::{BoardEvent, MetricsSnapshot, RecurringCardDef};
