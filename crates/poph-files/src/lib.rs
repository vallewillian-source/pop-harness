pub mod agent_avatar;
pub mod avatar;
pub mod blob;
pub mod config;
pub mod envelope;
pub mod error;
pub mod extraction;
pub mod file_type;
pub mod isolation;
pub mod outbound;
pub mod readers;
pub mod receiving;
pub mod vision_image;

pub use config::FileConfig;
pub use error::FileError;
pub use file_type::{Kind, classify};
pub use outbound::{OutboundFamily, OutboundType};
pub use receiving::{Content, FileMetadata, FilePart, ReceivedFile, receive};
