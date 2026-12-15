use std::{collections::BTreeMap, fs, path::Path};

use heck::ToUpperCamelCase;
use proc_macro2::TokenStream;
use prost_reflect::{DescriptorPool, FieldDescriptor, Kind, Value};
use quote::{format_ident, quote};
use syn::{parse::Parser, punctuated::Punctuated, Token};

pub fn rewrite(path: &Path, descriptors: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let pool = DescriptorPool::decode(descriptors)?;
    let option = pool
        .get_extension_by_name("types.secret")
        .ok_or("missing types.secret field option")?;
    let is_secret = |field: &FieldDescriptor| {
        field.options().get_extension(&option).as_ref() == &Value::Bool(true)
    };
    let mut messages = BTreeMap::new();
    for message in pool.all_messages() {
        if message.fields().any(|field| is_secret(&field)) {
            if message.parent_message().is_some() || message.package_name() != "types" {
                return Err(format!("unsupported secret message: {}", message.full_name()).into());
            }
            messages.insert(message.name().to_upper_camel_case(), message);
        }
    }

    let mut source = syn::parse_file(&fs::read_to_string(path)?)?;
    let mut implementations = Vec::new();
    for item in &mut source.items {
        let syn::Item::Struct(item) = item else {
            continue;
        };
        let Some(message) = messages.remove(&item.ident.to_string()) else {
            continue;
        };

        // Keep Prost's generated struct and Serde attributes. Replace its Message
        // derive because the scalar derive hardcodes String and generates a getter
        // that returns a plaintext slice. Use Prost's codecs for the actual bytes.
        for attribute in &mut item.attrs {
            if attribute.path().is_ident("derive") {
                let derives = Punctuated::<syn::Path, Token![,]>::parse_terminated
                    .parse2(attribute.meta.require_list()?.tokens.clone())?;
                let kept: Vec<_> = derives
                    .into_iter()
                    .filter(|derive| {
                        !derive
                            .segments
                            .last()
                            .is_some_and(|part| part.ident == "Message")
                    })
                    .collect();
                *attribute = syn::parse_quote!(#[derive(#(#kept),*)]);
            }
        }
        item.attrs
            .push(syn::parse_quote!(#[derive(Debug, Default)]));
        let mut codec = MessageCodec::default();
        let mut fields: Vec<_> = message.fields().collect();
        fields.sort_by_key(FieldDescriptor::number);
        for field in fields {
            let generated = item
                .fields
                .iter_mut()
                .find(|generated| {
                    generated
                        .ident
                        .as_ref()
                        .is_some_and(|ident| ident == field.name())
                })
                .ok_or_else(|| format!("missing generated field {}", field.full_name()))?;
            generated
                .attrs
                .retain(|attr| !attr.path().is_ident("prost"));
            codec.add_field(&field, is_secret(&field), generated)?;
        }
        implementations.extend(codec.finish(&item.ident)?);
    }
    if !messages.is_empty() {
        return Err(format!("missing generated secret messages: {:?}", messages.keys()).into());
    }
    source.items.extend(implementations);
    fs::write(path, prettyplease::unparse(&source))?;
    Ok(())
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
        generated: &mut syn::Field,
    ) -> Result<(), Box<dyn std::error::Error>> {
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
        let codec = match field.kind() {
            Kind::String => quote!(::prost::encoding::string),
            Kind::Message(_) if optional && !secret => quote!(::prost::encoding::message),
            _ => {
                return Err(
                    format!("unsupported field in secret message: {}", field.full_name()).into(),
                )
            }
        };
        if secret {
            if !optional {
                for attribute in &mut generated.attrs {
                    if attribute.path().is_ident("serde")
                        && attribute
                            .parse_args::<syn::MetaNameValue>()
                            .is_ok_and(|meta| meta.path.is_ident("skip_serializing_if"))
                    {
                        *attribute = syn::parse_quote!(
                            #[serde(skip_serializing_if = "crate::secret_string_is_empty")]
                        );
                    }
                }
            }
            generated.ty = if optional {
                syn::parse_quote!(Option<::hyperswitch_masking::Secret<String>>)
            } else {
                syn::parse_quote!(::hyperswitch_masking::Secret<String>)
            };
        }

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
        Ok(())
    }

    fn finish(self, name: &syn::Ident) -> syn::Result<Vec<syn::Item>> {
        let Self {
            encode,
            merge,
            len,
            getters,
        } = self;
        syn::parse2::<syn::File>(quote! {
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
        })
        .map(|file| file.items)
    }
}
