#![allow(clippy::large_enum_variant)]
#![allow(clippy::uninlined_format_args)]
#![allow(legacy_derive_helpers)]

pub const FILE_DESCRIPTOR_SET: &[u8] =
    tonic::include_file_descriptor_set!("connector_service_descriptor");

fn secret_string_is_empty(secret: &hyperswitch_masking::Secret<String>) -> bool {
    hyperswitch_masking::PeekInterface::peek(secret).is_empty()
}

mod secret_fields {
    include!(concat!(env!("OUT_DIR"), "/secret_fields.rs"));
}

mod types {
    pub use crate::secret_fields::*;
    tonic::include_proto!("types");
}

pub mod payments {
    pub use super::types::*;
}

pub mod health_check {
    tonic::include_proto!("grpc.health.v1");
}

pub mod dependency_health {
    tonic::include_proto!("ucs.health.v1");
}

pub mod payouts {
    pub use super::types::*;
}

pub mod surcharge {
    pub use super::types::*;
}

pub mod frm {
    pub use super::types::*;
}

pub mod auto_populate {
    include!(concat!(env!("OUT_DIR"), "/auto_populate_generated.rs"));
    pub use generated::*;
}
