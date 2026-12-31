//! Keep the published scalar encoding for fields represented by Secret<String> in Rust.
//! prost's extern_path replaces a whole message, so derive its fields from the same
//! descriptor as the rest of the API. Only optional strings and SecretString are supported.

use proc_macro2::TokenStream;
use prost_types::{field_descriptor_proto::Type, DescriptorProto, FileDescriptorSet};
use quote::{format_ident, quote};

struct MessageOverride {
    name: &'static str,
    // Match both the field number and name so schema changes cannot silently retarget an entry.
    strings: &'static [(i32, &'static str)],
}

const OVERRIDES: &[MessageOverride] = &[MessageOverride {
    name: "MandateReferenceDetails",
    strings: &[(1, "connector_mandate_id")],
}];

pub fn register(config: &mut prost_build::Config) {
    for &MessageOverride { name, .. } in OVERRIDES {
        config.extern_path(format!(".types.{name}"), format!("crate::types::{name}"));
    }
}

pub fn generate(descriptors: &FileDescriptorSet) -> Result<String, Box<dyn std::error::Error>> {
    let mut output = TokenStream::new();
    for &MessageOverride { name, strings } in OVERRIDES {
        let message = descriptors
            .file
            .iter()
            .filter(|file| file.package() == "types")
            .flat_map(|file| &file.message_type)
            .find(|message| message.name() == name)
            .ok_or_else(|| format!("missing message types.{name}"))?;
        output.extend(generate_message(message, strings)?);
    }
    Ok(prettyplease::unparse(&syn::parse2(output)?))
}

fn generate_message(
    message: &DescriptorProto,
    typed_strings: &[(i32, &str)],
) -> Result<TokenStream, String> {
    let name = format_ident!("{}", message.name());
    for &(tag, field_name) in typed_strings {
        let matches = message.field.iter().any(|field| {
            field.number() == tag
                && field.name() == field_name
                && field.r#type() == Type::String
                && field.proto3_optional()
        });
        if !matches {
            return Err(format!(
                "expected optional string {name}.{field_name} at tag {tag}"
            ));
        }
    }

    let mut fields = Vec::new();
    let mut getters = Vec::new();
    let mut encode = Vec::new();
    let mut lengths = Vec::new();
    let mut merge = Vec::new();
    for field in &message.field {
        let key = format_ident!("{}", field.name());
        let tag =
            u32::try_from(field.number()).map_err(|_| format!("invalid tag for {name}.{key}"))?;
        if !field.proto3_optional() {
            return Err(format!("expected optional field {name}.{key}"));
        }
        let typed = typed_strings.contains(&(field.number(), field.name()));
        let codec = match field.r#type() {
            Type::String => quote!(::prost::encoding::string),
            Type::Message if field.type_name() == ".types.SecretString" => {
                quote!(::prost::encoding::message)
            }
            _ => return Err(format!("unsupported field in typed message: {name}.{key}")),
        };

        // The existing SecretString message already implements prost::Message. Only
        // scalar overrides need to borrow the inner string for the wire codec.
        let (read, write) = if typed {
            (
                quote!(::hyperswitch_masking::PeekInterface::peek(value)),
                quote!(::hyperswitch_masking::PeekInterface::peek_mut(value)),
            )
        } else {
            (quote!(value), quote!(value))
        };
        let ty = if typed || field.r#type() == Type::Message {
            quote!(::hyperswitch_masking::Secret<String>)
        } else {
            // Preserve prost's getters for the unchanged optional scalars.
            getters.push(quote! {
                pub fn #key(&self) -> &str {
                    self.#key.as_deref().unwrap_or_default()
                }
            });
            quote!(String)
        };

        fields.push(quote! {
            #[serde(skip_serializing_if = "Option::is_none")]
            pub #key: Option<#ty>,
        });
        encode.push(quote! {
            if let Some(value) = &self.#key {
                #codec::encode(#tag, #read, buf);
            }
        });
        lengths.push(quote! {
            if let Some(value) = &self.#key {
                len += #codec::encoded_len(#tag, #read);
            }
        });
        merge.push(quote! {
            #tag => {
                let value = self.#key.get_or_insert_with(Default::default);
                #codec::merge(wire_type, #write, buf, ctx).map_err(|mut error| {
                    error.push(stringify!(#name), stringify!(#key));
                    error
                })
            }
        });
    }

    Ok(quote! {
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
        pub struct #name { #(#fields)* }

        impl #name { #(#getters)* }

        impl ::prost::Message for #name {
            fn encode_raw(&self, buf: &mut impl ::prost::bytes::BufMut) {
                #(#encode)*
            }

            fn encoded_len(&self) -> usize {
                let mut len = 0;
                #(#lengths)*
                len
            }

            fn merge_field(
                &mut self,
                tag: u32,
                wire_type: ::prost::encoding::WireType,
                buf: &mut impl ::prost::bytes::Buf,
                ctx: ::prost::encoding::DecodeContext,
            ) -> Result<(), ::prost::DecodeError> {
                match tag {
                    #(#merge)*
                    _ => ::prost::encoding::skip_field(wire_type, tag, buf, ctx),
                }
            }

            fn clear(&mut self) {
                *self = Self::default();
            }
        }
    })
}
