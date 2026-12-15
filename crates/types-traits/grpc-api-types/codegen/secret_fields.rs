use std::{collections::BTreeSet, fs, path::Path};

use heck::ToUpperCamelCase;
use proc_macro2::TokenStream;
use prost_reflect::{DescriptorPool, FieldDescriptor, FileDescriptor, Kind, Value};
use quote::{format_ident, quote};

/// Emit annotated message types directly, then let Prost refer to them
/// through extern_path when generating the remaining types and services.
pub fn generate(
    config: &mut prost_build::Config,
    out_dir: &Path,
    protos: &[&str],
    includes: &[&str],
) -> Result<(), Box<dyn std::error::Error>> {
    let descriptor_path = out_dir.join("secret_fields_descriptor.bin");
    prost_build::Config::new()
        .file_descriptor_set_path(&descriptor_path)
        .load_fds(protos, includes)?;
    let pool = DescriptorPool::decode(fs::read(descriptor_path)?.as_slice())?;
    let option = pool
        .get_extension_by_name("types.secret")
        .ok_or("missing types.secret field option")?;
    let is_secret = |field: &FieldDescriptor| {
        field.options().get_extension(&option).as_ref() == &Value::Bool(true)
    };

    let rpc_types: BTreeSet<_> = pool
        .services()
        .flat_map(|service| {
            service
                .methods()
                .flat_map(|method| {
                    [
                        method.input().full_name().to_owned(),
                        method.output().full_name().to_owned(),
                    ]
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut generated = Vec::new();
    for message in pool.all_messages() {
        if !message.fields().any(|field| is_secret(&field)) {
            continue;
        }
        if message.parent_message().is_some() || message.package_name() != "types" {
            return Err(format!("unsupported secret message: {}", message.full_name()).into());
        }

        let name = format_ident!("{}", message.name().to_upper_camel_case());
        let docs = doc_comment(message.parent_file(), message.path());
        let mut codec = MessageCodec::default();
        let mut fields: Vec<_> = message.fields().collect();
        fields.sort_by_key(FieldDescriptor::number);
        let declarations = fields
            .iter()
            .map(|field| codec.add_field(field, is_secret(field)))
            .collect::<Result<Vec<_>, _>>()?;
        let implementation = codec.finish(&name);
        generated.push(quote! {
            #docs
            #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, ::serde::Serialize, ::serde::Deserialize)]
            pub struct #name {
                #(#declarations)*
            }

            #implementation
        });
        // g2h expects a bare identifier for RPC types. The types module re-exports
        // those names. References inside nested messages need a qualified path.
        let rust_path = if rpc_types.contains(message.full_name()) {
            name.to_string()
        } else {
            format!("crate::secret_fields::{name}")
        };
        config.extern_path(format!(".{}", message.full_name()), rust_path);
    }

    let source = syn::parse2(quote!(#(#generated)*))?;
    fs::write(
        out_dir.join("secret_fields.rs"),
        prettyplease::unparse(&source),
    )?;
    Ok(())
}

fn doc_comment(file: FileDescriptor, path: &[i32]) -> TokenStream {
    file.file_descriptor_proto()
        .source_code_info
        .as_ref()
        .and_then(|info| info.location.iter().find(|location| location.path == path))
        .and_then(|location| location.leading_comments.as_deref())
        .map(|comment| quote!(#[doc = #comment]))
        .unwrap_or_default()
}

#[derive(Default)]
struct MessageCodec {
    encode: Vec<TokenStream>,
    merge: Vec<TokenStream>,
    len: Vec<TokenStream>,
    getters: Vec<TokenStream>,
}

impl MessageCodec {
    fn add_field(
        &mut self,
        field: &FieldDescriptor,
        secret: bool,
    ) -> Result<TokenStream, Box<dyn std::error::Error>> {
        if field.is_list()
            || field.is_map()
            || field.is_group()
            || field
                .containing_oneof()
                .is_some_and(|oneof| !oneof.is_synthetic())
        {
            return Err(
                format!("unsupported field in secret message: {}", field.full_name()).into(),
            );
        }
        let name = format_ident!("{}", field.name());
        let tag = field.number();
        let optional = field.supports_presence();
        let (codec, ty) = match field.kind() {
            Kind::String if secret => (
                quote!(::prost::encoding::string),
                quote!(::hyperswitch_masking::Secret<String>),
            ),
            Kind::String => (quote!(::prost::encoding::string), quote!(String)),
            Kind::Message(message)
                if optional && !secret && message.full_name() == "types.SecretString" =>
            {
                (
                    quote!(::prost::encoding::message),
                    quote!(::hyperswitch_masking::Secret<String>),
                )
            }
            _ => {
                return Err(
                    format!("unsupported field in secret message: {}", field.full_name()).into(),
                )
            }
        };
        let (ty, skip_empty) = if optional {
            (quote!(Option<#ty>), "Option::is_none")
        } else if secret {
            (ty, "crate::secret_string_is_empty")
        } else {
            (ty, "String::is_empty")
        };

        let value = if secret {
            quote!(::hyperswitch_masking::PeekInterface::peek(value))
        } else {
            quote!(value)
        };
        let mut_value = if optional {
            quote!(self.#name.get_or_insert_with(Default::default))
        } else {
            quote!(&mut self.#name)
        };
        let mut_value = if secret {
            quote!(::hyperswitch_masking::PeekInterface::peek_mut(#mut_value))
        } else {
            mut_value
        };
        self.merge
            .push(quote!(#tag => #codec::merge(wire_type, #mut_value, buf, ctx),));

        if optional {
            self.encode.push(quote! {
                if let Some(value) = &self.#name {
                    #codec::encode(#tag, #value, buf);
                }
            });
            self.len.push(quote! {
                self.#name.as_ref().map_or(0, |value| #codec::encoded_len(#tag, #value))
            });
            if !secret && matches!(field.kind(), Kind::String) {
                self.getters.push(quote! {
                    pub fn #name(&self) -> &str {
                        self.#name.as_deref().unwrap_or_default()
                    }
                });
            }
        } else {
            self.encode.push(quote! {
                let value = &self.#name;
                if !(#value).is_empty() {
                    #codec::encode(#tag, #value, buf);
                }
            });
            self.len.push(quote! {{
                let value = &self.#name;
                if (#value).is_empty() { 0 } else { #codec::encoded_len(#tag, #value) }
            }});
        }
        let docs = doc_comment(field.parent_file(), field.path());
        Ok(quote! {
            #docs
            #[serde(skip_serializing_if = #skip_empty)]
            pub #name: #ty,
        })
    }

    fn finish(self, name: &syn::Ident) -> TokenStream {
        let Self {
            encode,
            merge,
            len,
            getters,
        } = self;
        quote! {
            impl #name {
                #(#getters)*
            }

            impl ::prost::Message for #name {
                fn encode_raw(&self, buf: &mut impl ::prost::bytes::BufMut) {
                    #(#encode)*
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

                fn encoded_len(&self) -> usize {
                    0 #(+ #len)*
                }

                fn clear(&mut self) {
                    *self = Self::default();
                }
            }
        }
    }
}
