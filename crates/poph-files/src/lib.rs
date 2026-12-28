pub mod agent_avatar;
pub mod avatar;
pub mod blob;
pub mod config;
pub mod document;
pub mod envelope;
pub mod error;
pub mod extraction;
pub mod file_type;
pub mod gif_video;
pub mod isolation;
pub mod outbound;
pub mod readers;
pub mod receiving;
pub mod thumbnail;
pub mod video_frame;
pub mod vision_image;

pub use config::FileConfig;
pub use error::FileError;
pub use file_type::{InboundType, Kind, MediaKind, classify, classify_inbound};
pub use gif_video::store_gif_video;
pub use outbound::{OutboundFamily, OutboundType};
pub use receiving::{
    Content, FileMetadata, FilePart, ReceivedFile, StoredFile, read, receive, store, store_path,
    store_path_with_kind, store_with_kind,
};
