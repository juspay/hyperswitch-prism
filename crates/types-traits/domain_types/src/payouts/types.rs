use crate::errors::{IntegrationError, IntegrationErrorContext};
use crate::payment_method_data::PaymentMethodDataTypes;
use crate::payouts;
use crate::router_data_v2::RouterDataV2;
use crate::types::Connectors;
use crate::utils::{
    extract_connector_request_reference_id, extract_merchant_id_from_metadata, ForeignFrom,
    ForeignTryFrom,
};
use common_utils::metadata::MaskedMetadata;
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use payouts::payouts_types::PayoutFlowData;

const PROXY_CARD_NUMBER_TEMPLATE: &str = "{{$card_number}}";

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceCreateRequest,
        Connectors,
        &MaskedMetadata,
    )> for PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceCreateRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: value.description.clone(),
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl<T: PaymentMethodDataTypes> ForeignTryFrom<grpc_api_types::payouts::PayoutServiceCreateRequest>
    for payouts::payouts_types::PayoutCreateRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceCreateRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        // Preserve raw-enum validation: from_proto_money uses the defaulting accessor.
        grpc_api_types::payments::Currency::try_from(amount.currency).change_context(
            IntegrationError::InvalidDataFormat {
                field_name: "currency",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid currency".to_owned()),
                    ..Default::default()
                },
            },
        )?;
        let money = crate::money::from_proto_money(amount)?;

        let destination_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(value.destination_currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "destination_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid destination currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            connector_quote_id: value.connector_quote_id.clone(),
            connector_payout_id: value.connector_payout_id.clone(),
            money,
            destination_currency,
            priority: value
                .priority
                .map(|p| {
                    let pp = grpc_api_types::payouts::payout_enums::PayoutPriority::try_from(p)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "priority",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid payout priority".to_owned()),
                                ..Default::default()
                            },
                        })?;
                    common_enums::PayoutPriority::foreign_try_from(pp)
                })
                .transpose()?,
            connector_payout_method_id: value.connector_payout_method_id.clone(),
            webhook_url: value.webhook_url.clone(),
            payout_method_data,
            source_bank_data: value
                .source_bank_data
                .map(payouts::payout_method_data::Bank::foreign_try_from)
                .transpose()?,
            customer: value
                .customer
                .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
                .transpose()?,
            payout_connector_metadata: value
                .payout_connector_metadata
                .map(|m| {
                    common_utils::pii::SecretSerdeValue::foreign_try_from((
                        m,
                        "payout_connector_metadata",
                    ))
                })
                .transpose()?,
        })
    }
}

impl crate::utils::ForeignFrom<common_enums::PayoutStatus>
    for grpc_api_types::payouts::payout_enums::PayoutStatus
{
    fn foreign_from(status: common_enums::PayoutStatus) -> Self {
        match status {
            common_enums::PayoutStatus::Success => Self::Success,
            common_enums::PayoutStatus::Failure => Self::Failed,
            common_enums::PayoutStatus::Cancelled => Self::Cancelled,
            common_enums::PayoutStatus::Initiated => Self::Initiated,
            common_enums::PayoutStatus::Expired => Self::Expired,
            common_enums::PayoutStatus::Reversed => Self::Reversed,
            common_enums::PayoutStatus::Pending => Self::Pending,
            common_enums::PayoutStatus::Ineligible => Self::Ineligible,
            common_enums::PayoutStatus::NotPermitted => Self::NotPermitted,
            common_enums::PayoutStatus::RequiresCreation => Self::RequiresCreation,
            common_enums::PayoutStatus::RequiresConfirmation => Self::RequiresConfirmation,
            common_enums::PayoutStatus::RequiresPayoutMethodData => Self::RequiresPayoutMethodData,
            common_enums::PayoutStatus::RequiresFulfillment => Self::RequiresFulfillment,
            common_enums::PayoutStatus::RequiresVendorAccountCreation => {
                Self::RequiresVendorAccountCreation
            }
            common_enums::PayoutStatus::ManualReview => Self::ManualReview,
        }
    }
}

impl From<payouts::payouts_types::PayoutCreateResponse>
    for grpc_api_types::payouts::PayoutServiceCreateResponse
{
    fn from(response: payouts::payouts_types::PayoutCreateResponse) -> Self {
        let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
            response.payout_status,
        ) as i32;

        Self {
            merchant_payout_id: response.merchant_payout_id,
            payout_status: Some(payout_status),
            connector_payout_id: response.connector_payout_id,
            error: None,
            status_code: u32::from(response.status_code),
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::payout_enums::PayoutPriority>
    for common_enums::PayoutPriority
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::payout_enums::PayoutPriority,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match value {
            grpc_api_types::payouts::payout_enums::PayoutPriority::Instant => Ok(Self::Instant),
            grpc_api_types::payouts::payout_enums::PayoutPriority::Fast => Ok(Self::Fast),
            grpc_api_types::payouts::payout_enums::PayoutPriority::Regular => Ok(Self::Regular),
            grpc_api_types::payouts::payout_enums::PayoutPriority::Wire => Ok(Self::Wire),
            grpc_api_types::payouts::payout_enums::PayoutPriority::CrossBorder => {
                Ok(Self::CrossBorder)
            }
            grpc_api_types::payouts::payout_enums::PayoutPriority::Internal => Ok(Self::Internal),
            grpc_api_types::payouts::payout_enums::PayoutPriority::Unspecified => {
                Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "priority",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Payout priority unspecified is not allowed".to_owned()
                        ),
                        ..Default::default()
                    },
                }))
            }
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::payout_enums::PayoutRecipientType>
    for common_enums::PayoutRecipientType
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::payout_enums::PayoutRecipientType,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match value {
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::Individual => {
                Ok(Self::Individual)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::Company => {
                Ok(Self::Company)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::NonProfit => {
                Ok(Self::NonProfit)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::PublicSector => {
                Ok(Self::PublicSector)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::NaturalPerson => {
                Ok(Self::NaturalPerson)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::Business => {
                Ok(Self::Business)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::Personal => {
                Ok(Self::Personal)
            }
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::Unspecified => {
                Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "recipient_type",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Payout recipient type unspecified is not allowed".to_owned()
                        ),
                        ..Default::default()
                    },
                }))
            }
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::CardProxyPayout>
    for payouts::payout_method_data::CardPayout<crate::payment_method_data::VaultTokenHolder>
{
    type Error = IntegrationError;

    fn foreign_try_from(
        card: grpc_api_types::payouts::CardProxyPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        required_proxy_card_field(
            card.card_number,
            "payout_method_data.card_proxy.card_number",
        )?;
        let card_network = card
            .card_network
            .map(|network| {
                grpc_api_types::payments::CardNetwork::try_from(network)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "payout_method_data.card_proxy.card_network",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "CardProxy contains an unknown card network value".to_owned(),
                            ),
                            suggested_action: Some(
                                "Provide a supported card network or omit card_network".to_owned(),
                            ),
                            doc_url: None,
                        },
                    })
                    .and_then(common_enums::CardNetwork::foreign_try_from)
            })
            .transpose()?;

        Ok(Self {
            // The opaque reference travels only in InjectorTokenData.
            card_number: PROXY_CARD_NUMBER_TEMPLATE.to_string().into(),
            expiry_month: required_proxy_card_field(
                card.card_exp_month,
                "payout_method_data.card_proxy.card_exp_month",
            )?,
            expiry_year: required_proxy_card_field(
                card.card_exp_year,
                "payout_method_data.card_proxy.card_exp_year",
            )?,
            card_holder_name: card.card_holder_name,
            card_network,
        })
    }
}

pub fn required_proxy_card_field(
    value: Option<hyperswitch_masking::Secret<String>>,
    field_name: &'static str,
) -> Result<hyperswitch_masking::Secret<String>, error_stack::Report<IntegrationError>> {
    value
        .filter(|value| !value.peek().trim().is_empty())
        .ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name,
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "CardProxy requires a non-empty `{field_name}` value"
                    )),
                    suggested_action: Some(format!(
                        "Provide the external-vault alias in `{field_name}`"
                    )),
                    doc_url: None,
                },
            })
        })
}

impl ForeignTryFrom<grpc_api_types::payouts::CardPayout>
    for payouts::payout_method_data::CardPayout
{
    type Error = IntegrationError;
    fn foreign_try_from(
        card: grpc_api_types::payouts::CardPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let card_network =
            card.card_network
                .map(|n| {
                    let network = grpc_api_types::payments::CardNetwork::try_from(n)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "card_network",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid card network".to_owned()),
                                ..Default::default()
                            },
                        })?;
                    common_enums::CardNetwork::foreign_try_from(network)
                })
                .transpose()?;
        Ok(payouts::payout_method_data::CardPayout {
            card_number: std::str::FromStr::from_str(
                &card
                    .card_number
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_number",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Card number is required for card payout".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .clone(),
            )
            .map_err(|e| {
                error_stack::Report::new(IntegrationError::InvalidDataFormat {
                    field_name: "card_number",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid card number".to_owned()),
                        ..Default::default()
                    },
                })
                .attach_printable(format!("{e:?}"))
            })?,
            expiry_month: ::hyperswitch_masking::Secret::new(
                card.card_exp_month
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_exp_month",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Card expiry month is required".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
            expiry_year: ::hyperswitch_masking::Secret::new(
                card.card_exp_year
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "card_exp_year",
                            context: IntegrationErrorContext {
                                additional_context: Some("Card expiry year is required".to_owned()),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
            card_holder_name: card
                .card_holder_name
                .map(|m| ::hyperswitch_masking::Secret::new(m.peek().to_string())),
            card_network,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::AchBankTransferPayout>
    for payouts::payout_method_data::AchBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        ach: grpc_api_types::payouts::AchBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_name = ach
            .bank_name
            .map(|bn| {
                common_enums::BankNames::try_from(
                    grpc_api_types::payouts::BankNames::try_from(bn)
                        .map(|b| b.as_str_name())
                        .unwrap_or_default(),
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "bank_name",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid bank name".to_owned()),
                        ..Default::default()
                    },
                })
            })
            .transpose()?;
        let bank_country_code =
            ach.bank_country_code
                .map(|bcc| {
                    let cc = grpc_api_types::payments::CountryAlpha2::try_from(bcc)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "country_code",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid bank country code".to_owned()),
                                ..Default::default()
                            },
                        })?;
                    common_enums::CountryAlpha2::foreign_try_from(cc)
                })
                .transpose()?;

        Ok(payouts::payout_method_data::AchBankTransfer {
            bank_name,
            bank_country_code,
            bank_city: ach.bank_city,
            bank_account_number: ach
                .bank_account_number
                .map(|acc| ::hyperswitch_masking::Secret::new(acc.peek().to_string()))
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "bank_account_number",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Bank account number is required for ACH".to_owned()
                            ),
                            ..Default::default()
                        },
                    })
                })?,
            bank_routing_number: ach
                .bank_routing_number
                .map(|r| ::hyperswitch_masking::Secret::new(r.peek().to_string()))
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "bank_routing_number",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Bank routing number is required for ACH".to_owned()
                            ),
                            ..Default::default()
                        },
                    })
                })?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::BacsBankTransferPayout>
    for payouts::payout_method_data::BacsBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        bacs: grpc_api_types::payouts::BacsBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_name = bacs
            .bank_name
            .map(|bn| {
                common_enums::BankNames::try_from(
                    grpc_api_types::payouts::BankNames::try_from(bn)
                        .map(|b| b.as_str_name())
                        .unwrap_or_default(),
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "bank_name",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid bank name".to_owned()),
                        ..Default::default()
                    },
                })
            })
            .transpose()?;
        let bank_country_code =
            bacs.bank_country_code
                .map(|bcc| {
                    let cc = grpc_api_types::payments::CountryAlpha2::try_from(bcc)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "country_code",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid bank country code".to_owned()),
                                ..Default::default()
                            },
                        })?;
                    common_enums::CountryAlpha2::foreign_try_from(cc)
                })
                .transpose()?;
        Ok(payouts::payout_method_data::BacsBankTransfer {
            bank_name,
            bank_country_code,
            bank_city: bacs.bank_city,
            bank_account_number: bacs
                .bank_account_number
                .map(|acc| ::hyperswitch_masking::Secret::new(acc.peek().to_string()))
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "bank_account_number",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Bank account number is required for Bacs".to_owned()
                            ),
                            ..Default::default()
                        },
                    })
                })?,
            bank_sort_code: bacs
                .bank_sort_code
                .map(|sc| ::hyperswitch_masking::Secret::new(sc.peek().to_string()))
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "bank_sort_code",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Bank sort code is required for Bacs".to_owned()
                            ),
                            ..Default::default()
                        },
                    })
                })?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::SepaBankTransferPayout>
    for payouts::payout_method_data::SepaBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        sepa: grpc_api_types::payouts::SepaBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_name = sepa
            .bank_name
            .map(|bn| {
                common_enums::BankNames::try_from(
                    grpc_api_types::payouts::BankNames::try_from(bn)
                        .map(|b| b.as_str_name())
                        .unwrap_or_default(),
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "bank_name",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid bank name".to_owned()),
                        ..Default::default()
                    },
                })
            })
            .transpose()?;
        let bank_country_code =
            sepa.bank_country_code
                .map(|bcc| {
                    let cc = grpc_api_types::payments::CountryAlpha2::try_from(bcc)
                        .change_context(IntegrationError::InvalidDataFormat {
                            field_name: "country_code",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid bank country code".to_owned()),
                                ..Default::default()
                            },
                        })?;
                    common_enums::CountryAlpha2::foreign_try_from(cc)
                })
                .transpose()?;
        Ok(payouts::payout_method_data::SepaBankTransfer {
            bank_name,
            bank_country_code,
            bank_city: sepa.bank_city,
            iban: ::hyperswitch_masking::Secret::new(
                sepa.iban
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "iban",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "IBAN is required for SEPA bank transfer".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
            bic: sepa
                .bic
                .map(|b| ::hyperswitch_masking::Secret::new(b.peek().to_string())),
            account_holder_name: sepa
                .account_holder_name
                .map(|n| ::hyperswitch_masking::Secret::new(n.peek().to_string())),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::TrustlyBankTransferPayout>
    for payouts::payout_method_data::TrustlyBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        trustly: grpc_api_types::payouts::TrustlyBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_country_code = {
            let cc = grpc_api_types::payments::CountryAlpha2::try_from(trustly.bank_country_code)
                .change_context(IntegrationError::InvalidDataFormat {
                field_name: "bank_country_code",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid bank country code".to_owned()),
                    ..Default::default()
                },
            })?;
            common_enums::CountryAlpha2::foreign_try_from(cc)?
        };
        Ok(payouts::payout_method_data::TrustlyBankTransfer {
            iban: trustly
                .iban
                .map(|i| ::hyperswitch_masking::Secret::new(i.peek().to_string())),
            bank_account_number: trustly
                .bank_account_number
                .map(|n| ::hyperswitch_masking::Secret::new(n.peek().to_string())),
            bank_number: trustly
                .bank_number
                .map(|n| ::hyperswitch_masking::Secret::new(n.peek().to_string())),
            bank_country_code,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::TesBankTransferPayout>
    for payouts::payout_method_data::TesBankTransfer
{
    type Error = IntegrationError;

    fn foreign_try_from(
        tes: grpc_api_types::payouts::TesBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            bank_account_number: tes.bank_account_number.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "payout_method_data.tes.bank_account_number",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "TES requires a Chilean bank account number".into()
                        ),
                        ..Default::default()
                    },
                })
            })?,
            bank_code: tes.bank_code,
            bank_account_type: tes
                .bank_account_type
                .map(common_enums::BankType::foreign_try_from)
                .transpose()
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "payout_method_data.tes.bank_account_type",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid TES bank account type".into()),
                        ..Default::default()
                    },
                })?,
            account_holder_name: tes.account_holder_name,
            tax_id: tes.tax_id,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PixBankTransferPayout>
    for payouts::payout_method_data::PixBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        pix: grpc_api_types::payouts::PixBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_name = pix
            .bank_name
            .map(|bn| {
                common_enums::BankNames::try_from(
                    grpc_api_types::payouts::BankNames::try_from(bn)
                        .map(|b| b.as_str_name())
                        .unwrap_or_default(),
                )
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "bank_name",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid bank name".to_owned()),
                        suggested_action: Some(
                            "Provide a valid bank name for the Pix payout method data".to_owned(),
                        ),
                        doc_url: None,
                    },
                })
            })
            .transpose()?;
        Ok(payouts::payout_method_data::PixBankTransfer {
            bank_name,
            bank_branch: pix.bank_branch,
            bank_account_number: pix.bank_account_number.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "bank_account_number",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Bank account number is required for Pix bank transfer".to_owned()
                        ),
                        suggested_action: Some(
                            "Provide the recipient's bank account number in the `bank_account_number` field of the Pix payout method data".to_owned()
                        ),
                        doc_url: None,
                    },
                })
            })?,
            tax_id: pix.tax_id,
            ispb: pix.ispb,
            bank_code: pix.bank_code,
            bank_account_type: pix
                .bank_account_type
                .map(|bank_type_raw| {
                    common_enums::BankType::foreign_try_from(bank_type_raw).change_context(
                        IntegrationError::InvalidDataFormat {
                            field_name: "payout_method_data.bank_account_type",
                            context: IntegrationErrorContext {
                                additional_context: Some(format!(
                                    "unsupported bank_account_type value: {bank_type_raw}"
                                )),
                                suggested_action: Some(
                                    "Provide a valid bank account type".to_string(),
                                ),
                                doc_url: None,
                            },
                        },
                    )
                })
                .transpose()?,
            account_holder_name: pix.account_holder_name,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::TedBankTransferPayout>
    for payouts::payout_method_data::TedBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        ted: grpc_api_types::payouts::TedBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let bank_name =
            ted.bank_name
                .map(|bn| {
                    grpc_api_types::payouts::BankNames::try_from(bn)
                        .map_err(|_| {
                            error_stack::report!(IntegrationError::InvalidDataFormat {
                                field_name: "bank_name",
                                context: IntegrationErrorContext {
                                    additional_context: Some(format!("Unknown bank name: {bn}")),
                                    suggested_action: Some(
                                        "Provide a valid bank name for the TED payout method data"
                                            .to_owned(),
                                    ),
                                    doc_url: None,
                                },
                            })
                        })
                        .and_then(|b| {
                            common_enums::BankNames::try_from(b.as_str_name())
                                .change_context(IntegrationError::InvalidDataFormat {
                                field_name: "bank_name",
                                context: IntegrationErrorContext {
                                    additional_context: Some("Invalid bank name".to_owned()),
                                    suggested_action: Some(
                                        "Provide a valid bank name for the TED payout method data"
                                            .to_owned(),
                                    ),
                                    doc_url: None,
                                },
                            })
                        })
                })
                .transpose()?;
        Ok(payouts::payout_method_data::TedBankTransfer {
            bank_name,
            bank_code: ted.bank_code,
            ispb: ted.ispb,
            bank_branch: ted.bank_branch,
            bank_account_number: ted.bank_account_number.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "bank_account_number",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Bank account number is required for TED bank transfer".to_owned(),
                        ),
                        suggested_action: Some(
                            "Provide the recipient's bank account number in the `bank_account_number` field of the TED payout method data".to_owned(),
                        ),
                        doc_url: None,
                    },
                })
            })?,
            bank_account_type: ted
                .bank_account_type
                .map(|bank_type_raw| {
                    common_enums::BankType::foreign_try_from(bank_type_raw).change_context(
                        IntegrationError::InvalidDataFormat {
                            field_name: "payout_method_data.bank_account_type",
                            context: IntegrationErrorContext {
                                additional_context: Some(format!(
                                    "unsupported bank_account_type value: {bank_type_raw}"
                                )),
                                suggested_action: Some(
                                    "Provide a valid bank account type".to_string(),
                                ),
                                doc_url: None,
                            },
                        },
                    )
                })
                .transpose()?,
            tax_id: ted.tax_id,
            account_holder_name: ted.account_holder_name,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PixKeyBankTransferPayout>
    for payouts::payout_method_data::PixKeyBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        pix: grpc_api_types::payouts::PixKeyBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::PixKeyBankTransfer {
            pix_key: pix.pix_key.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "pix_key",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Pix key is required for Pix key bank transfer".to_owned()
                        ),
                        suggested_action: Some(
                            "Provide the recipient's Pix key (CPF, CNPJ, phone, email, or random key) in the `pix_key` field of the Pix key payout method data".to_owned()
                        ),
                        doc_url: None,
                    },
                })
            })?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PixEmvBankTransferPayout>
    for payouts::payout_method_data::PixEmvBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        pix: grpc_api_types::payouts::PixEmvBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::PixEmvBankTransfer {
            emv: pix.emv.ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "emv",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "EMV is required for Pix EMV bank transfer".to_owned()
                        ),
                        suggested_action: Some(
                            "Provide the EMV QR code payload in the `emv` field of the Pix EMV payout method data".to_owned()
                        ),
                        doc_url: None,
                    },
                })
            })?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayshapBankTransferPayout>
    for payouts::payout_method_data::PayshapBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        payshap: grpc_api_types::payouts::PayshapBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            bank_name: match payshap.bank_name() {
                grpc_api_types::payments::BankNames::Unspecified => None,
                _ => Some(common_enums::BankNames::foreign_try_from(
                    payshap.bank_name(),
                )?),
            },
            account_holder_name: payshap.account_holder_name,
            bank_account_number: payshap.bank_account_number.ok_or(
                IntegrationError::InvalidDataFormat {
                    field_name: "bank_account_number",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Bank account number is required for Payshap Bank Transfer".to_string(),
                        ),
                        ..Default::default()
                    },
                },
            )?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayshapProxyBankTransferPayout>
    for payouts::payout_method_data::PayshapProxyBankTransfer
{
    type Error = IntegrationError;
    fn foreign_try_from(
        payshap_proxy: grpc_api_types::payouts::PayshapProxyBankTransferPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::PayshapProxyBankTransfer {
            cellphone: payshap_proxy.cellphone,
            shap_id: payshap_proxy.shap_id,
        })
    }
}

struct DecryptedWalletData {
    pan: cards::CardNumber,
    expiry_month: hyperswitch_masking::Secret<String>,
    expiry_year: hyperswitch_masking::Secret<String>,
    card_holder_name: Option<hyperswitch_masking::Secret<String>>,
    card_network: Option<common_enums::CardNetwork>,
}

impl DecryptedWalletData {
    fn try_from_fields(
        pan: Option<cards::CardNumber>,
        expiry_month: Option<hyperswitch_masking::Secret<String>>,
        expiry_year: Option<hyperswitch_masking::Secret<String>>,
        card_holder_name: Option<hyperswitch_masking::Secret<String>>,
        card_network: Option<i32>,
        pan_field: &'static str,
    ) -> Result<Self, error_stack::Report<IntegrationError>> {
        let card_network = card_network
            .map(|network| {
                let network = grpc_api_types::payments::CardNetwork::try_from(network)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "card_network",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid card network".to_owned()),
                            ..Default::default()
                        },
                    })?;
                common_enums::CardNetwork::foreign_try_from(network)
            })
            .transpose()?;
        let pan = pan.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: pan_field,
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "DPAN is required for decrypted wallet payouts".to_owned()
                    ),
                    ..Default::default()
                },
            })
        })?;
        let pan = std::str::FromStr::from_str(pan.peek()).map_err(|error| {
            error_stack::Report::new(IntegrationError::InvalidDataFormat {
                field_name: pan_field,
                context: IntegrationErrorContext {
                    additional_context: Some(format!("Invalid {pan_field}")),
                    ..Default::default()
                },
            })
            .attach_printable(format!("{error:?}"))
        })?;
        let expiry_month = expiry_month.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "expiry_month",
                context: IntegrationErrorContext {
                    additional_context: Some("Card expiry month is required".to_owned()),
                    ..Default::default()
                },
            })
        })?;
        let expiry_year = expiry_year.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "expiry_year",
                context: IntegrationErrorContext {
                    additional_context: Some("Card expiry year is required".to_owned()),
                    ..Default::default()
                },
            })
        })?;
        Ok(Self {
            pan,
            expiry_month,
            expiry_year,
            card_holder_name,
            card_network,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::ApplePayDecrypt>
    for payouts::payout_method_data::ApplePayDecrypt
{
    type Error = IntegrationError;

    fn foreign_try_from(
        apple: grpc_api_types::payouts::ApplePayDecrypt,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let data = DecryptedWalletData::try_from_fields(
            apple.dpan,
            apple.expiry_month,
            apple.expiry_year,
            apple.card_holder_name,
            apple.card_network,
            "dpan",
        )?;
        Ok(Self {
            dpan: data.pan,
            expiry_month: data.expiry_month,
            expiry_year: data.expiry_year,
            card_holder_name: data.card_holder_name,
            card_network: data.card_network,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::GooglePayDecrypt>
    for payouts::payout_method_data::GooglePayDecrypt
{
    type Error = IntegrationError;

    fn foreign_try_from(
        google: grpc_api_types::payouts::GooglePayDecrypt,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let data = DecryptedWalletData::try_from_fields(
            google.application_primary_account_number,
            google.expiry_month,
            google.expiry_year,
            google.card_holder_name,
            google.card_network,
            "application_primary_account_number",
        )?;
        Ok(Self {
            application_primary_account_number: data.pan,
            expiry_month: data.expiry_month,
            expiry_year: data.expiry_year,
            card_holder_name: data.card_holder_name,
            card_network: data.card_network,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::Paypal> for payouts::payout_method_data::Paypal {
    type Error = IntegrationError;
    fn foreign_try_from(
        paypal: grpc_api_types::payouts::Paypal,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::Paypal {
            email: paypal
                .email
                .map(|e| {
                    e.peek().to_string().parse().map_err(|err| {
                        error_stack::Report::new(IntegrationError::InvalidDataFormat {
                            field_name: "email",
                            context: IntegrationErrorContext {
                                additional_context: Some("Invalid email".to_owned()),
                                ..Default::default()
                            },
                        })
                        .attach_printable(format!("{err:?}"))
                    })
                })
                .transpose()?,
            telephone_number: paypal
                .telephone_number
                .map(|t| ::hyperswitch_masking::Secret::new(t.peek().to_string())),
            paypal_id: paypal
                .paypal_id
                .map(|p| ::hyperswitch_masking::Secret::new(p.peek().to_string())),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::Venmo> for payouts::payout_method_data::Venmo {
    type Error = IntegrationError;
    fn foreign_try_from(
        venmo: grpc_api_types::payouts::Venmo,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::Venmo {
            telephone_number: venmo
                .telephone_number
                .map(|t| ::hyperswitch_masking::Secret::new(t.peek().to_string())),
        })
    }
}

fn wallet_recipient_identifier(
    value: Option<Secret<String>>,
    field_name: &'static str,
) -> Result<Secret<String>, IntegrationError> {
    let value = value.ok_or(IntegrationError::MissingRequiredField {
        field_name,
        context: IntegrationErrorContext::default(),
    })?;
    let identifier = value.peek();
    if identifier.trim().is_empty() {
        return Err(IntegrationError::InvalidDataFormat {
            field_name,
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Wallet recipient identifier must be non-blank.".to_owned(),
                ),
                ..Default::default()
            },
        });
    }
    Ok(value)
}

fn wallet_recipient_email(
    value: Option<Secret<String>>,
    field_name: &'static str,
) -> Result<common_utils::Email, IntegrationError> {
    wallet_recipient_identifier(value, field_name)?
        .peek()
        .parse()
        .map_err(|_| IntegrationError::InvalidDataFormat {
            field_name,
            context: IntegrationErrorContext {
                additional_context: Some("Invalid wallet recipient email.".to_owned()),
                ..Default::default()
            },
        })
}

impl ForeignTryFrom<grpc_api_types::payouts::Skrill> for payouts::payout_method_data::Skrill {
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::Skrill,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            email: wallet_recipient_email(value.email, "payout_method_data.skrill.email")?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::SkrillOneTap>
    for payouts::payout_method_data::SkrillOneTap
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::SkrillOneTap,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            consumer_id: wallet_recipient_identifier(
                value.connector_consumer_id,
                "payout_method_data.skrill_one_tap.connector_consumer_id",
            )?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::Neteller> for payouts::payout_method_data::Neteller {
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::Neteller,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            email: wallet_recipient_email(value.email, "payout_method_data.neteller.email")?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::Mifinity> for payouts::payout_method_data::Mifinity {
    type Error = IntegrationError;
    fn foreign_try_from(
        mifinity: grpc_api_types::payouts::Mifinity,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let destination_account = mifinity.destination_account.ok_or_else(|| {
            error_stack::Report::new(IntegrationError::MissingRequiredField {
                field_name: "destination_account",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "MiFinity wallet payout requires a destination_account (email or MiFinity account number)."
                            .to_owned(),
                    ),
                    ..Default::default()
                },
            })
        })?;
        Ok(payouts::payout_method_data::Mifinity {
            destination_account: ::hyperswitch_masking::Secret::new(
                destination_account.peek().to_string(),
            ),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::InteracPayout>
    for payouts::payout_method_data::Interac
{
    type Error = IntegrationError;
    fn foreign_try_from(
        interac: grpc_api_types::payouts::InteracPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::Interac {
            email: interac
                .email
                .ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "email",
                        context: IntegrationErrorContext {
                            additional_context: Some("Email is required for Interac".to_owned()),
                            ..Default::default()
                        },
                    })
                })?
                .peek()
                .to_string()
                .parse()
                .map_err(|e| {
                    error_stack::Report::new(IntegrationError::InvalidDataFormat {
                        field_name: "email",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid email".to_owned()),
                            ..Default::default()
                        },
                    })
                    .attach_printable(format!("{e:?}"))
                })?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::OpenBankingPayout>
    for payouts::payout_method_data::OpenBanking
{
    type Error = IntegrationError;
    fn foreign_try_from(
        ob: grpc_api_types::payouts::OpenBankingPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::OpenBanking {
            account_holder_name: ::hyperswitch_masking::Secret::new(
                ob.account_holder_name
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "account_holder_name",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Account holder name is required for OpenBanking".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
            iban: ::hyperswitch_masking::Secret::new(
                ob.iban
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "iban",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "IBAN is required for OpenBanking".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::OpenBankingUkPayout>
    for payouts::payout_method_data::OpenBankingUk
{
    type Error = IntegrationError;
    fn foreign_try_from(
        obuk: grpc_api_types::payouts::OpenBankingUkPayout,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payout_method_data::OpenBankingUk {
            account_holder_name: ::hyperswitch_masking::Secret::new(
                obuk.account_holder_name
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "account_holder_name",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "Account holder name is required for OpenBankingUK".to_owned()
                                ),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
            iban: ::hyperswitch_masking::Secret::new(
                obuk.iban
                    .ok_or_else(|| {
                        error_stack::report!(IntegrationError::MissingRequiredField {
                            field_name: "iban",
                            context: IntegrationErrorContext {
                                additional_context: Some("IBAN is required for SEPA".to_owned()),
                                ..Default::default()
                            },
                        })
                    })?
                    .peek()
                    .to_string(),
            ),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::Passthrough>
    for payouts::payout_method_data::Passthrough
{
    type Error = IntegrationError;
    fn foreign_try_from(
        pt: grpc_api_types::payouts::Passthrough,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let token_type = grpc_api_types::payments::PaymentMethodType::try_from(pt.token_type)
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "token_type",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid pass through token type".to_owned()),
                    ..Default::default()
                },
            })?;
        let token_type_opt =
            Option::<common_enums::PaymentMethodType>::foreign_try_from(token_type)?;
        let token_type = token_type_opt.ok_or_else(|| {
            error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "token_type",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid pass through token type".to_owned()),
                    ..Default::default()
                },
            })
        })?;
        Ok(payouts::payout_method_data::Passthrough {
            psp_token: ::hyperswitch_masking::Secret::new(pt.psp_token),
            psp_customer_id: pt.psp_customer_id,
            token_type,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutMethod>
    for payouts::payout_method_data::PayoutMethodData<crate::payment_method_data::VaultTokenHolder>
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutMethod,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        match value.payout_method_data {
            Some(grpc_api_types::payouts::payout_method::PayoutMethodData::CardProxy(card)) => {
                Ok(Self::Card(
                    payouts::payout_method_data::CardPayout::foreign_try_from(card)?,
                ))
            }
            _ => Err(IntegrationError::InvalidDataFormat {
                field_name: "payout_method_data",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Vault-holder payout requests require CardProxy data".to_owned(),
                    ),
                    suggested_action: Some(
                        "Use CardProxy for proxy payouts and the PCI holder for normal payouts"
                            .to_owned(),
                    ),
                    doc_url: None,
                },
            }
            .into()),
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutMethod>
    for payouts::payout_method_data::PayoutMethodData
{
    type Error = IntegrationError;
    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutMethod,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let data = value.payout_method_data.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payout_method_data",
                context: IntegrationErrorContext {
                    additional_context: Some("Payout method data is required".to_owned()),
                    ..Default::default()
                },
            })
        })?;

        match data {
            grpc_api_types::payouts::payout_method::PayoutMethodData::Card(card) => Ok(Self::Card(
                payouts::payout_method_data::CardPayout::foreign_try_from(card)?,
            )),
            grpc_api_types::payouts::payout_method::PayoutMethodData::CardProxy(_) => {
                // Proxy requests use the VaultTokenHolder conversion, not the PCI holder.
                Err(IntegrationError::InvalidDataFormat {
                    field_name: "payout_method_data.card_proxy",
                    context: IntegrationErrorContext {
                        additional_context: Some("CardProxy requires VaultTokenHolder".to_owned()),
                        ..Default::default()
                    },
                }
                .into())
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Ach(ach) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Ach(
                    payouts::payout_method_data::AchBankTransfer::foreign_try_from(ach)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Bacs(bacs) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Bacs(
                    payouts::payout_method_data::BacsBankTransfer::foreign_try_from(bacs)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Sepa(sepa) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Sepa(
                    payouts::payout_method_data::SepaBankTransfer::foreign_try_from(sepa)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Tes(tes) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Tes(
                    payouts::payout_method_data::TesBankTransfer::foreign_try_from(tes)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Pix(pix) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Pix(
                    payouts::payout_method_data::PixBankTransfer::foreign_try_from(pix)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::PixKey(pix_key) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::PixKey(
                    payouts::payout_method_data::PixKeyBankTransfer::foreign_try_from(pix_key)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::PixEmv(pix_emv) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::PixEmv(
                    payouts::payout_method_data::PixEmvBankTransfer::foreign_try_from(pix_emv)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Ted(ted) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Ted(
                    payouts::payout_method_data::TedBankTransfer::foreign_try_from(ted)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Trustly(trustly) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Trustly(
                    payouts::payout_method_data::TrustlyBankTransfer::foreign_try_from(trustly)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Payshap(payshap) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::Payshap(
                    payouts::payout_method_data::PayshapBankTransfer::foreign_try_from(payshap)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::PayshapProxy(
                payshap_proxy,
            ) => Ok(Self::Bank(payouts::payout_method_data::Bank::PayshapProxy(
                payouts::payout_method_data::PayshapProxyBankTransfer::foreign_try_from(
                    payshap_proxy,
                )?,
            ))),
            grpc_api_types::payouts::payout_method::PayoutMethodData::ApplePayDecrypt(
                apple_pay_decrypt,
            ) => Ok(Self::Wallet(
                payouts::payout_method_data::Wallet::ApplePayDecrypt(
                    payouts::payout_method_data::ApplePayDecrypt::foreign_try_from(
                        apple_pay_decrypt,
                    )?,
                ),
            )),
            grpc_api_types::payouts::payout_method::PayoutMethodData::GooglePayDecrypt(
                google_pay_decrypt,
            ) => Ok(Self::Wallet(
                payouts::payout_method_data::Wallet::GooglePayDecrypt(
                    payouts::payout_method_data::GooglePayDecrypt::foreign_try_from(
                        google_pay_decrypt,
                    )?,
                ),
            )),
            grpc_api_types::payouts::payout_method::PayoutMethodData::Paypal(paypal) => {
                Ok(Self::Wallet(payouts::payout_method_data::Wallet::Paypal(
                    payouts::payout_method_data::Paypal::foreign_try_from(paypal)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Venmo(venmo) => {
                Ok(Self::Wallet(payouts::payout_method_data::Wallet::Venmo(
                    payouts::payout_method_data::Venmo::foreign_try_from(venmo)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Skrill(value) => {
                Ok(Self::Wallet(payouts::payout_method_data::Wallet::Skrill(
                    payouts::payout_method_data::Skrill::foreign_try_from(value)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::SkrillOneTap(value) => Ok(
                Self::Wallet(payouts::payout_method_data::Wallet::SkrillOneTap(
                    payouts::payout_method_data::SkrillOneTap::foreign_try_from(value)?,
                )),
            ),
            grpc_api_types::payouts::payout_method::PayoutMethodData::Neteller(value) => {
                Ok(Self::Wallet(payouts::payout_method_data::Wallet::Neteller(
                    payouts::payout_method_data::Neteller::foreign_try_from(value)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Mifinity(mifinity) => {
                Ok(Self::Wallet(payouts::payout_method_data::Wallet::Mifinity(
                    payouts::payout_method_data::Mifinity::foreign_try_from(mifinity)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Interac(interac) => Ok(
                Self::BankRedirect(payouts::payout_method_data::BankRedirect::Interac(
                    payouts::payout_method_data::Interac::foreign_try_from(interac)?,
                )),
            ),
            grpc_api_types::payouts::payout_method::PayoutMethodData::OpenBankingUk(
                open_banking_uk,
            ) => Ok(Self::BankRedirect(
                payouts::payout_method_data::BankRedirect::OpenBankingUk(
                    payouts::payout_method_data::OpenBankingUk::foreign_try_from(open_banking_uk)?,
                ),
            )),
            grpc_api_types::payouts::payout_method::PayoutMethodData::OpenBanking(open_banking) => {
                Ok(Self::Bank(payouts::payout_method_data::Bank::OpenBanking(
                    payouts::payout_method_data::OpenBanking::foreign_try_from(open_banking)?,
                )))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::Passthrough(passthrough) => {
                Ok(Self::Passthrough(
                    payouts::payout_method_data::Passthrough::foreign_try_from(passthrough)?,
                ))
            }
            grpc_api_types::payouts::payout_method::PayoutMethodData::GiftCard(gift_card) => {
                let gift_card_type = gift_card.gift_card_type.ok_or_else(|| {
                    error_stack::report!(IntegrationError::MissingRequiredField {
                        field_name: "gift_card_type",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "Gift card payout brand is required".to_owned(),
                            ),
                            ..Default::default()
                        },
                    })
                })?;
                match gift_card_type {
                    grpc_api_types::payouts::gift_card_payout_data::GiftCardType::PaysafeCard(
                        paysafe_card,
                    ) => Ok(Self::GiftCard(
                        payouts::payout_method_data::GiftCardPayout::PaySafeCard(
                            payouts::payout_method_data::PaysafeCardPayout {
                                paysafecard_account_id: paysafe_card.paysafecard_account_id,
                            },
                        ),
                    )),
                }
            }
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::SourceBankData> for payouts::payout_method_data::Bank {
    type Error = IntegrationError;
    fn foreign_try_from(
        value: grpc_api_types::payouts::SourceBankData,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let data = value.source_bank_data.ok_or_else(|| {
            error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "source_bank_data",
                context: IntegrationErrorContext {
                    additional_context: Some("Source bank data is required".to_owned()),
                    suggested_action: Some(
                        "Provide the source bank details (ACH, BACS, SEPA, Pix, etc.) in the `source_bank_data` field of the payout request".to_owned()
                    ),
                    doc_url: None,
                },
            })
        })?;

        match data {
            grpc_api_types::payouts::source_bank_data::SourceBankData::Ach(ach) => Ok(Self::Ach(
                payouts::payout_method_data::AchBankTransfer::foreign_try_from(ach)?,
            )),
            grpc_api_types::payouts::source_bank_data::SourceBankData::Bacs(bacs) => Ok(
                Self::Bacs(payouts::payout_method_data::BacsBankTransfer::foreign_try_from(bacs)?),
            ),
            grpc_api_types::payouts::source_bank_data::SourceBankData::Sepa(sepa) => Ok(
                Self::Sepa(payouts::payout_method_data::SepaBankTransfer::foreign_try_from(sepa)?),
            ),
            grpc_api_types::payouts::source_bank_data::SourceBankData::Pix(pix) => Ok(Self::Pix(
                payouts::payout_method_data::PixBankTransfer::foreign_try_from(pix)?,
            )),
            grpc_api_types::payouts::source_bank_data::SourceBankData::PixKey(pix_key) => {
                Ok(Self::PixKey(
                    payouts::payout_method_data::PixKeyBankTransfer::foreign_try_from(pix_key)?,
                ))
            }
            grpc_api_types::payouts::source_bank_data::SourceBankData::PixEmv(pix_emv) => {
                Ok(Self::PixEmv(
                    payouts::payout_method_data::PixEmvBankTransfer::foreign_try_from(pix_emv)?,
                ))
            }
            grpc_api_types::payouts::source_bank_data::SourceBankData::Payshap(payshap) => {
                Ok(Self::Payshap(
                    payouts::payout_method_data::PayshapBankTransfer::foreign_try_from(payshap)?,
                ))
            }
            grpc_api_types::payouts::source_bank_data::SourceBankData::PayshapProxy(
                payshap_proxy,
            ) => Ok(Self::PayshapProxy(
                payouts::payout_method_data::PayshapProxyBankTransfer::foreign_try_from(
                    payshap_proxy,
                )?,
            )),
            grpc_api_types::payouts::source_bank_data::SourceBankData::Trustly(trustly) => {
                Ok(Self::Trustly(
                    payouts::payout_method_data::TrustlyBankTransfer::foreign_try_from(trustly)?,
                ))
            }
            grpc_api_types::payouts::source_bank_data::SourceBankData::Ted(ted) => Ok(Self::Ted(
                payouts::payout_method_data::TedBankTransfer::foreign_try_from(ted)?,
            )),
            grpc_api_types::payouts::source_bank_data::SourceBankData::Tes(tes) => Ok(Self::Tes(
                payouts::payout_method_data::TesBankTransfer::foreign_try_from(tes)?,
            )),
        }
    }
}

impl<T: PaymentMethodDataTypes>
    ForeignTryFrom<grpc_api_types::payouts::PayoutServiceTransferRequest>
    for payouts::payouts_types::PayoutTransferRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceTransferRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        grpc_api_types::payments::Currency::try_from(amount.currency).change_context(
            IntegrationError::InvalidDataFormat {
                field_name: "currency",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid currency".to_owned()),
                    ..Default::default()
                },
            },
        )?;
        let money = crate::money::from_proto_money(amount)?;

        let destination_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(value.destination_currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "destination_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid destination currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        let priority = value
            .priority
            .map(|priority| {
                grpc_api_types::payouts::payout_enums::PayoutPriority::try_from(priority)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "priority",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid payout priority".to_owned()),
                            ..Default::default()
                        },
                    })
            })
            .transpose()?
            .map(common_enums::PayoutPriority::foreign_try_from)
            .transpose()?;

        let customer = value
            .customer
            .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
            .transpose()?;

        let address = value
            .address
            .map(payouts::payouts_types::PayoutAddress::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            connector_quote_id: value.connector_quote_id.clone(),
            connector_payout_id: value.connector_payout_id.clone(),
            money,
            destination_currency,
            priority,
            connector_payout_method_id: value.connector_payout_method_id,
            webhook_url: value.webhook_url,
            payout_method_data,
            source_bank_data: value
                .source_bank_data
                .map(payouts::payout_method_data::Bank::foreign_try_from)
                .transpose()?,
            customer,
            address,
            connector_eligibility_reference_id: value.connector_eligibility_reference_id,
            payout_connector_metadata: value
                .payout_connector_metadata
                .map(|m| {
                    common_utils::pii::SecretSerdeValue::foreign_try_from((
                        m,
                        "payout_connector_metadata",
                    ))
                })
                .transpose()?,
            billing_descriptor: value.billing_descriptor.as_ref().map(|descriptor| {
                crate::connector_types::BillingDescriptor::from((descriptor, None, None))
            }),
            funds_transfer_type: value
                .funds_transfer_type
                .filter(|value| {
                    *value
                        != i32::from(grpc_api_types::payouts::PayoutFundsTransferType::Unspecified)
                })
                .map(payouts::payouts_types::PayoutFundsTransferType::foreign_try_from)
                .transpose()?,
            purpose: value
                .purpose
                .filter(|value| {
                    *value
                        != i32::from(
                            grpc_api_types::payouts::payout_enums::PayoutPurpose::Unspecified,
                        )
                })
                .map(payouts::payouts_types::PayoutPurpose::foreign_try_from)
                .transpose()?,
            vendor_account_details: value
                .vendor_account_details
                .map(payouts::payouts_types::PayoutVendorAccountDetails::foreign_try_from)
                .transpose()?,
        })
    }
}

fn payout_source_of_funds_from_proto(
    value: Option<i32>,
) -> Result<
    Option<payouts::payouts_types::PayoutSourceOfFunds>,
    error_stack::Report<IntegrationError>,
> {
    use grpc_api_types::payouts::PayoutSourceOfFunds as Grpc;
    use payouts::payouts_types::PayoutSourceOfFunds as Domain;
    value
        .map(|value| {
            let invalid = || {
                error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "vendor_account_details.source_of_funds",
                    context: crate::errors::IntegrationErrorContext {
                        additional_context: Some(format!(
                            "Unknown PayoutSourceOfFunds enum value: {value}"
                        )),
                        ..Default::default()
                    },
                })
            };
            Ok(match Grpc::try_from(value).map_err(|_| invalid())? {
                Grpc::Credit => Some(Domain::Credit),
                Grpc::Debit => Some(Domain::Debit),
                Grpc::Prepaid => Some(Domain::Prepaid),
                Grpc::DepositAccount => Some(Domain::DepositAccount),
                Grpc::MobileMoneyAccount => Some(Domain::MobileMoneyAccount),
                Grpc::Cash => Some(Domain::Cash),
                Grpc::Unspecified => None,
            })
        })
        .transpose()
        .map(Option::flatten)
}

impl ForeignTryFrom<i32> for payouts::payouts_types::PayoutFundsTransferType {
    type Error = IntegrationError;

    fn foreign_try_from(value: i32) -> Result<Self, error_stack::Report<Self::Error>> {
        use grpc_api_types::payouts::PayoutFundsTransferType as Ftt;

        let invalid = || IntegrationError::InvalidDataFormat {
            field_name: "funds_transfer_type",
            context: crate::errors::IntegrationErrorContext {
                additional_context: Some(format!(
                    "Unknown PayoutFundsTransferType enum value: {value}"
                )),
                ..Default::default()
            },
        };

        match Ftt::try_from(value).change_context(invalid())? {
            Ftt::AccountToAccount => Ok(Self::AccountToAccount),
            Ftt::FundsTransfer => Ok(Self::FundsTransfer),
            Ftt::CrossBorderMoneyTransfer => Ok(Self::CrossBorderMoneyTransfer),
            Ftt::PeerToPeer => Ok(Self::PeerToPeer),
            Ftt::StagedDigitalWalletTransfer => Ok(Self::StagedDigitalWalletTransfer),
            Ftt::FundsDisbursement => Ok(Self::FundsDisbursement),
            Ftt::LoyaltyPayments => Ok(Self::LoyaltyPayments),
            Ftt::PayrollAndPensionDisbursements => Ok(Self::PayrollAndPensionDisbursements),
            Ftt::OnlineGambling => Ok(Self::OnlineGambling),
            Ftt::MastercardPersonToPerson => Ok(Self::MastercardPersonToPerson),
            Ftt::MastercardTransferToOwnAccount => Ok(Self::MastercardTransferToOwnAccount),
            Ftt::MastercardBusinessDisbursement => Ok(Self::MastercardBusinessDisbursement),
            Ftt::MastercardBusinessToBusiness => Ok(Self::MastercardBusinessToBusiness),
            Ftt::MastercardGamingRepay => Ok(Self::MastercardGamingRepay),
            Ftt::Unspecified => Err(invalid().into()),
        }
    }
}

impl ForeignTryFrom<i32> for payouts::payouts_types::PayoutPurpose {
    type Error = IntegrationError;

    fn foreign_try_from(value: i32) -> Result<Self, error_stack::Report<Self::Error>> {
        use grpc_api_types::payouts::payout_enums::PayoutPurpose as ProtoPurpose;

        let invalid = || IntegrationError::InvalidDataFormat {
            field_name: "purpose",
            context: crate::errors::IntegrationErrorContext {
                additional_context: Some(format!("Unknown PayoutPurpose enum value: {value}")),
                ..Default::default()
            },
        };

        match ProtoPurpose::try_from(value).change_context(invalid())? {
            ProtoPurpose::FamilySupport => Ok(Self::FamilySupport),
            ProtoPurpose::Expatriation => Ok(Self::Expatriation),
            ProtoPurpose::TravelAndTourism => Ok(Self::TravelAndTourism),
            ProtoPurpose::Education => Ok(Self::Education),
            ProtoPurpose::MedicalTreatment => Ok(Self::MedicalTreatment),
            ProtoPurpose::EmergencyNeed => Ok(Self::EmergencyNeed),
            ProtoPurpose::Leisure => Ok(Self::Leisure),
            ProtoPurpose::Savings => Ok(Self::Savings),
            ProtoPurpose::Gifts => Ok(Self::Gifts),
            ProtoPurpose::Donations => Ok(Self::Donations),
            ProtoPurpose::FinancialServices => Ok(Self::FinancialServices),
            ProtoPurpose::ItServices => Ok(Self::ItServices),
            ProtoPurpose::Investment => Ok(Self::Investment),
            ProtoPurpose::Insurance => Ok(Self::Insurance),
            ProtoPurpose::LoanPayment => Ok(Self::LoanPayment),
            ProtoPurpose::Pension => Ok(Self::Pension),
            ProtoPurpose::Royalties => Ok(Self::Royalties),
            ProtoPurpose::Other => Ok(Self::Other),
            ProtoPurpose::Income => Ok(Self::Income),
            ProtoPurpose::Unspecified => Err(invalid().into()),
        }
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutAddress>
    for payouts::payouts_types::PayoutAddress
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutAddress,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            shipping_address: value
                .shipping_address
                .map(crate::payment_address::Address::foreign_try_from)
                .transpose()?,
            billing_address: value
                .billing_address
                .map(crate::payment_address::Address::foreign_try_from)
                .transpose()?,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payments::Customer> for payouts::payouts_types::PayoutCustomer {
    type Error = IntegrationError;

    fn foreign_try_from(
        customer: grpc_api_types::payments::Customer,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let email = customer
            .email
            .map(|email_str| {
                common_utils::pii::Email::try_from(email_str.expose()).map_err(|e| {
                    error_stack::Report::new(IntegrationError::InvalidDataFormat {
                        field_name: "customer.email",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid email".to_owned()),
                            ..Default::default()
                        },
                    })
                    .attach_printable(format!("{e:?}"))
                })
            })
            .transpose()?;

        let date_of_birth = customer
            .date_of_birth
            .map(|date_of_birth| {
                Secret::<time::Date>::foreign_try_from((
                    date_of_birth.expose(),
                    "customer.date_of_birth",
                ))
            })
            .transpose()?;

        Ok(Self {
            name: customer.name,
            email,
            merchant_customer_id: customer.id,
            connector_customer_id: customer.connector_customer_id,
            phone_number: customer.phone_number,
            phone_country_code: customer.phone_country_code,
            date_of_birth,
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutVendorAccountDetails>
    for payouts::payouts_types::PayoutVendorAccountDetails
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutVendorAccountDetails,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(payouts::payouts_types::PayoutVendorAccountDetails {
            vendor_details: value
                .vendor_details
                .map(|vd| {
                    Ok::<_, error_stack::Report<IntegrationError>>(
                        payouts::payouts_types::PayoutVendorDetails {
                            account_type: payout_account_type_from_proto(vd.account_type)?,
                            vendor_type: bank_holder_type_from_proto(
                                vd.vendor_type,
                                "vendor_type",
                            )?,
                            vendor_category_code: vd.vendor_category_code,
                            vendor_url: vd.vendor_url,
                            vendor_name: vd.vendor_name,
                            statement_descriptor: vd.statement_descriptor,
                            owners_provided: vd.owners_provided,
                            card_payments_enabled: vd.card_payments_enabled,
                            transfers_enabled: vd.transfers_enabled,
                            company_tax_id: vd.company_tax_id,
                            address: vd
                                .address
                                .map(crate::payment_address::Address::foreign_try_from)
                                .transpose()?,
                            merchant_sender_reference_id: vd.merchant_sender_reference_id,
                            source_of_funds: payout_source_of_funds_from_proto(vd.source_of_funds)?,
                        },
                    )
                })
                .transpose()?,
            individual_details: value
                .individual_details
                .map(|id| {
                    Ok::<_, error_stack::Report<IntegrationError>>(
                        payouts::payouts_types::PayoutIndividualDetails {
                            first_name: id.first_name,
                            last_name: id.last_name,
                            phone: id.phone,
                            ssn_last_4: id.ssn_last_4,
                            id_number: id.id_number,
                            date_of_birth: id.date_of_birth,
                            tos_acceptance_date: id.tos_acceptance_date,
                            tos_acceptance_ip: id.tos_acceptance_ip,
                            external_account_account_holder_type: bank_holder_type_from_proto(
                                id.external_account_account_holder_type,
                                "external_account_account_holder_type",
                            )?,
                            address: id
                                .address
                                .map(crate::payment_address::Address::foreign_try_from)
                                .transpose()?,
                            merchant_sender_reference_id: id.merchant_sender_reference_id,
                            source_of_funds: payout_source_of_funds_from_proto(id.source_of_funds)?,
                        },
                    )
                })
                .transpose()?,
        })
    }
}

fn payout_account_type_from_proto(
    value: Option<i32>,
) -> Result<Option<payouts::payouts_types::PayoutAccountType>, error_stack::Report<IntegrationError>>
{
    match value {
        None => Ok(None),
        Some(value) => {
            match grpc_api_types::payouts::payout_enums::PayoutAccountType::try_from(value) {
                Ok(grpc_api_types::payouts::payout_enums::PayoutAccountType::Custom) => {
                    Ok(Some(payouts::payouts_types::PayoutAccountType::Custom))
                }
                Ok(grpc_api_types::payouts::payout_enums::PayoutAccountType::Express) => {
                    Ok(Some(payouts::payouts_types::PayoutAccountType::Express))
                }
                Ok(grpc_api_types::payouts::payout_enums::PayoutAccountType::Standard) => {
                    Ok(Some(payouts::payouts_types::PayoutAccountType::Standard))
                }
                Ok(_) => Ok(None),
                Err(_) => Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                    field_name: "account_type",
                    context: crate::errors::IntegrationErrorContext {
                        additional_context: Some("Unknown account type".to_string()),
                        suggested_action: Some(
                            "Send the account type as custom, express or standard".to_string(),
                        ),
                        doc_url: None,
                    },
                })),
            }
        }
    }
}

fn bank_holder_type_from_proto(
    value: Option<i32>,
    field_name: &'static str,
) -> Result<Option<common_enums::BankHolderType>, error_stack::Report<IntegrationError>> {
    match value {
        None => Ok(None),
        Some(value) => match grpc_api_types::payouts::BankHolderType::try_from(value) {
            Ok(grpc_api_types::payouts::BankHolderType::Business) => {
                Ok(Some(common_enums::BankHolderType::Business))
            }
            Ok(grpc_api_types::payouts::BankHolderType::Personal) => {
                Ok(Some(common_enums::BankHolderType::Personal))
            }
            Ok(_) => Ok(None),
            Err(_) => Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name,
                context: crate::errors::IntegrationErrorContext {
                    additional_context: Some(format!("Unknown {field_name}")),
                    suggested_action: Some("Send the field as personal or business".to_string()),
                    doc_url: None,
                },
            })),
        },
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutServiceGetRequest>
    for payouts::payouts_types::PayoutGetRequest
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceGetRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            merchant_payout_id: value.merchant_payout_id,
            connector_payout_id: value.connector_payout_id,
            customer: value
                .customer
                .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
                .transpose()?,
            source_bank_data: value
                .source_bank_data
                .map(payouts::payout_method_data::Bank::foreign_try_from)
                .transpose()?,
            payout_method_type: value
                .payout_method_type
                .map(
                    |raw| -> Result<
                        Option<common_enums::PaymentMethodType>,
                        error_stack::Report<IntegrationError>,
                    > {
                        let pt = grpc_api_types::payments::PaymentMethodType::try_from(raw)
                            .change_context(IntegrationError::InvalidDataFormat {
                                field_name: "payout_method_type",
                                context: IntegrationErrorContext {
                                    additional_context: Some(format!(
                                        "unknown PaymentMethodType value: {raw}"
                                    )),
                                    suggested_action: Some(
                                        "Provide a valid payout_method_type".to_string(),
                                    ),
                                    doc_url: None,
                                },
                            })?;
                        Option::<common_enums::PaymentMethodType>::foreign_try_from(pt)
                            .change_context(IntegrationError::InvalidDataFormat {
                                field_name: "payout_method_type",
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "unsupported payout_method_type".to_string(),
                                    ),
                                    suggested_action: Some(
                                        "Provide a valid payout_method_type".to_string(),
                                    ),
                                    doc_url: None,
                                },
                            })
                    },
                )
                .transpose()?
                .flatten(),
        })
    }
}

impl ForeignTryFrom<grpc_api_types::payouts::PayoutServiceVoidRequest>
    for payouts::payouts_types::PayoutVoidRequest
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceVoidRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        Ok(Self {
            merchant_payout_id: value.merchant_payout_id,
            connector_payout_id: value.connector_payout_id,
        })
    }
}

impl<T: PaymentMethodDataTypes> ForeignTryFrom<grpc_api_types::payouts::PayoutServiceStageRequest>
    for payouts::payouts_types::PayoutStageRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceStageRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        let source_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(amount.currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let destination_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(value.destination_currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "destination_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid destination currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let customer = value
            .customer
            .clone()
            .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
            .transpose()?;
        let browser_info = value
            .browser_info
            .clone()
            .map(crate::router_request_types::BrowserInformation::foreign_try_from)
            .transpose()?;
        let address = value
            .address
            .clone()
            .map(payouts::payouts_types::PayoutAddress::foreign_try_from)
            .transpose()?;
        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_quote_id: value.merchant_quote_id.clone(),
            amount: common_utils::types::MinorUnit::new(amount.minor_amount),
            source_currency,
            destination_currency,
            payout_method_data,
            customer,
            browser_info,
            address,
        })
    }
}

impl<T: PaymentMethodDataTypes>
    ForeignTryFrom<grpc_api_types::payouts::PayoutServiceCreateLinkRequest>
    for payouts::payouts_types::PayoutCreateLinkRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceCreateLinkRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        let source_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(amount.currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let destination_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(value.destination_currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "destination_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid destination currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        let priority = value
            .priority
            .map(|priority| {
                grpc_api_types::payouts::payout_enums::PayoutPriority::try_from(priority)
                    .change_context(IntegrationError::InvalidDataFormat {
                        field_name: "priority",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid payout priority".to_owned()),
                            ..Default::default()
                        },
                    })
            })
            .transpose()?
            .map(common_enums::PayoutPriority::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            connector_quote_id: value.connector_quote_id.clone(),
            connector_payout_id: value.connector_payout_id.clone(),
            amount: common_utils::types::MinorUnit::new(amount.minor_amount),
            source_currency,
            destination_currency,
            priority,
            connector_payout_method_id: value.connector_payout_method_id,
            webhook_url: value.webhook_url,
            payout_method_data,
        })
    }
}

impl<T: PaymentMethodDataTypes>
    ForeignTryFrom<grpc_api_types::payouts::PayoutServiceCreateRecipientRequest>
    for payouts::payouts_types::PayoutCreateRecipientRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceCreateRecipientRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        let source_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(amount.currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        let payout_recipient_type =
            grpc_api_types::payouts::payout_enums::PayoutRecipientType::try_from(
                value.recipient_type,
            )
            .change_context(IntegrationError::InvalidDataFormat {
                field_name: "recipient_type",
                context: IntegrationErrorContext {
                    additional_context: Some("Invalid payout recipient type".to_owned()),
                    ..Default::default()
                },
            })?;

        let customer = value
            .customer
            .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
            .transpose()?;

        let address = value
            .address
            .map(payouts::payouts_types::PayoutAddress::foreign_try_from)
            .transpose()?;

        let vendor_account_details = value
            .vendor_account_details
            .map(payouts::payouts_types::PayoutVendorAccountDetails::foreign_try_from)
            .transpose()?;

        let sender_details = value
            .sender_details
            .map(crate::connector_types::SenderDetails::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            amount: common_utils::types::MinorUnit::new(amount.minor_amount),
            source_currency,
            payout_method_data,
            recipient_type: common_enums::PayoutRecipientType::foreign_try_from(
                payout_recipient_type,
            )?,
            customer,
            address,
            vendor_account_details,
            sender_details,
        })
    }
}

impl<T: PaymentMethodDataTypes>
    ForeignTryFrom<grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountRequest>
    for payouts::payouts_types::PayoutEnrollDisburseAccountRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        let source_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(amount.currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let destination_currency = value
            .destination_currency
            .map(|currency| {
                let curr = grpc_api_types::payments::Currency::try_from(currency).change_context(
                    IntegrationError::InvalidDataFormat {
                        field_name: "destination_currency",
                        context: IntegrationErrorContext {
                            additional_context: Some("Invalid currency".to_owned()),
                            ..Default::default()
                        },
                    },
                )?;
                common_enums::Currency::foreign_try_from(curr)
            })
            .transpose()?;

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        let customer = value
            .customer
            .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
            .transpose()?;

        let vendor_account_details = value
            .vendor_account_details
            .map(payouts::payouts_types::PayoutVendorAccountDetails::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            amount: common_utils::types::MinorUnit::new(amount.minor_amount),
            source_currency,
            destination_currency,
            payout_method_data,
            customer,
            vendor_account_details,
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceTransferRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceTransferRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: value.description.clone(),
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceGetRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceGetRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceVoidRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceVoidRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceStageRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceStageRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_quote_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: value.test_mode,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceCreateLinkRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceCreateLinkRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceCreateRecipientRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceCreateRecipientRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

pub fn generate_payout_create_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutCreate,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutCreateRequest<T>,
        super::payouts_types::PayoutCreateResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceCreateResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => Ok(grpc_api_types::payouts::PayoutServiceCreateResponse::from(
            response,
        )),
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceCreateResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_transfer_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutTransfer,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutTransferRequest<T>,
        super::payouts_types::PayoutTransferResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceTransferResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(grpc_api_types::payouts::PayoutServiceTransferResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                error: None,
                status_code: u32::from(response.status_code),
            })
        }
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceTransferResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_get_response(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutGet,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutGetRequest,
        super::payouts_types::PayoutGetResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceGetResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(grpc_api_types::payouts::PayoutServiceGetResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                error: None,
                status_code: u32::from(response.status_code),
            })
        }
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceGetResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_void_response(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutVoid,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutVoidRequest,
        super::payouts_types::PayoutVoidResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceVoidResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(grpc_api_types::payouts::PayoutServiceVoidResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                error: None,
                status_code: u32::from(response.status_code),
            })
        }
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceVoidResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_stage_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutStage,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutStageRequest<T>,
        super::payouts_types::PayoutStageResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceStageResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(grpc_api_types::payouts::PayoutServiceStageResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                error: None,
                status_code: u32::from(response.status_code),
                connector_metadata: response.payout_connector_metadata,
            })
        }
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceStageResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
            connector_metadata: None,
        }),
    }
}

pub fn generate_payout_create_link_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutCreateLink,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutCreateLinkRequest<T>,
        super::payouts_types::PayoutCreateLinkResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceCreateLinkResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(grpc_api_types::payouts::PayoutServiceCreateLinkResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                error: None,
                status_code: u32::from(response.status_code),
            })
        }
        Err(err) => Ok(grpc_api_types::payouts::PayoutServiceCreateLinkResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                err.attempt_status
                    .clone()
                    .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                    .unwrap_or_default() as i32,
            ),
            connector_payout_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    description: err.reason.clone(),
                    user_guidance_message: None,
                }),
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                    code: None,
                    message: err.network_error_message.clone(),
                    network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                        advice_code: err.network_advice_code.clone(),
                        decline_code: err.network_decline_code.clone(),
                        error_message: err.network_error_message.clone(),
                    }),
                }),
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_create_recipient_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutCreateRecipient,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutCreateRecipientRequest<T>,
        super::payouts_types::PayoutCreateRecipientResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceCreateRecipientResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            let connector_metadata = response
                .payout_connector_metadata
                .map(
                    |meta| -> Result<_, error_stack::Report<crate::errors::ConnectorError>> {
                        Ok(hyperswitch_masking::Secret::new(
                            serde_json::to_string(meta.peek()).change_context(
                                crate::errors::ConnectorError::ResponseDeserializationFailed {
                                    context: Default::default(),
                                },
                            )?,
                        ))
                    },
                )
                .transpose()?;
            Ok(
                grpc_api_types::payouts::PayoutServiceCreateRecipientResponse {
                    merchant_payout_id: response.merchant_payout_id,
                    payout_status: Some(payout_status),
                    connector_payout_id: response.connector_payout_id,
                    error: None,
                    status_code: u32::from(response.status_code),
                    connector_metadata,
                },
            )
        }
        Err(err) => Ok(
            grpc_api_types::payouts::PayoutServiceCreateRecipientResponse {
                merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
                payout_status: Some(
                    err.attempt_status
                        .clone()
                        .map(grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from)
                        .unwrap_or_default() as i32,
                ),
                connector_payout_id: err.connector_transaction_id.clone(),
                error: Some(grpc_api_types::payouts::ErrorInfo {
                    unified_details: Some(grpc_api_types::payouts::UnifiedErrorDetails {
                        code: Some(err.code.clone()),
                        message: Some(err.message.clone()),
                        description: err.reason.clone(),
                        user_guidance_message: None,
                    }),
                    connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                        code: Some(err.code.clone()),
                        message: Some(err.message.clone()),
                        reason: err.reason.clone(),
                        connector_transaction_id: err.connector_transaction_id.clone(),
                        status: None,
                    }),
                    issuer_details: Some(grpc_api_types::payouts::IssuerErrorDetails {
                        code: None,
                        message: err.network_error_message.clone(),
                        network_details: Some(grpc_api_types::payouts::NetworkErrorDetails {
                            advice_code: err.network_advice_code.clone(),
                            decline_code: err.network_decline_code.clone(),
                            error_message: err.network_error_message.clone(),
                        }),
                    }),
                }),
                status_code: u32::from(err.status_code),
                connector_metadata: None,
            },
        ),
    }
}

impl<T: PaymentMethodDataTypes>
    ForeignTryFrom<grpc_api_types::payouts::PayoutMethodEligibilityRequest>
    for payouts::payouts_types::PayoutEligibilityRequest<T>
where
    payouts::payout_method_data::PayoutMethodData<T>:
        ForeignTryFrom<grpc_api_types::payouts::PayoutMethod, Error = IntegrationError>,
{
    type Error = IntegrationError;

    fn foreign_try_from(
        value: grpc_api_types::payouts::PayoutMethodEligibilityRequest,
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let amount = match value.amount {
            Some(amount) => amount,
            None => {
                return Err(error_stack::report!(
                    IntegrationError::MissingRequiredField {
                        field_name: "amount",
                        context: IntegrationErrorContext {
                            additional_context: Some("Amount is required".to_owned()),
                            ..Default::default()
                        },
                    }
                ));
            }
        };

        // Validate the source currency even though eligibility uses destination currency.
        let _source_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(amount.currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let destination_currency = {
            let curr = grpc_api_types::payments::Currency::try_from(value.destination_currency)
                .change_context(IntegrationError::InvalidDataFormat {
                    field_name: "destination_currency",
                    context: IntegrationErrorContext {
                        additional_context: Some("Invalid destination currency".to_owned()),
                        ..Default::default()
                    },
                })?;
            common_enums::Currency::foreign_try_from(curr)?
        };

        let payout_method_data = value
            .payout_method_data
            .map(payouts::payout_method_data::PayoutMethodData::<T>::foreign_try_from)
            .transpose()?;

        let customer = value
            .customer
            .map(payouts::payouts_types::PayoutCustomer::foreign_try_from)
            .transpose()?;

        let address = value
            .address
            .map(payouts::payouts_types::PayoutAddress::foreign_try_from)
            .transpose()?;

        Ok(Self {
            merchant_payout_id: value.merchant_payout_id.clone(),
            money: crate::money::from_proto_money(amount)?,
            destination_currency,
            payout_method_data,
            source_bank_data: value
                .source_bank_data
                .map(payouts::payout_method_data::Bank::foreign_try_from)
                .transpose()?,
            customer,
            address,
        })
    }
}

impl
    ForeignTryFrom<(
        grpc_api_types::payouts::PayoutMethodEligibilityRequest,
        Connectors,
        &MaskedMetadata,
    )> for payouts::payouts_types::PayoutFlowData
{
    type Error = IntegrationError;

    fn foreign_try_from(
        (value, connectors, metadata): (
            grpc_api_types::payouts::PayoutMethodEligibilityRequest,
            Connectors,
            &MaskedMetadata,
        ),
    ) -> Result<Self, error_stack::Report<Self::Error>> {
        let merchant_id = extract_merchant_id_from_metadata(metadata)?;

        Ok(Self {
            merchant_id,
            payout_id: value.merchant_payout_id.clone().unwrap_or_default(),
            connectors: connectors.into(),
            vault_headers: crate::types::extract_headers_from_metadata(metadata),
            connector_request_reference_id: extract_connector_request_reference_id(
                &value.merchant_request_id,
            ),
            raw_connector_response: None,
            connector_response_headers: None,
            raw_connector_request: None,
            typed_connector_request: None,
            typed_connector_response: None,
            access_token: value.access_token.map(|token| {
                crate::connector_types::ServerAuthenticationTokenResponseData {
                    access_token: token,
                    token_type: None,
                    expires_in: None,
                }
            }),
            test_mode: None,
            description: None,
            merchant_request_id: value.merchant_request_id.clone(),
        })
    }
}

pub fn generate_payout_eligibility_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutEligibility,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutEligibilityRequest<T>,
        super::payouts_types::PayoutEligibilityResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutMethodEligibilityResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            let connector_metadata = response.connector_metadata.as_ref().map(|value| {
                hyperswitch_masking::Secret::new(
                    hyperswitch_masking::PeekInterface::peek(value).to_string(),
                )
            });

            Ok(grpc_api_types::payouts::PayoutMethodEligibilityResponse {
                merchant_payout_id: response.merchant_payout_id,
                payout_status: Some(payout_status),
                connector_payout_id: response.connector_payout_id,
                payout_eligible: response.payout_eligible,
                error: None,
                status_code: u32::from(response.status_code),
                connector_metadata,
                connector_eligibility_reference_id: response.connector_eligibility_reference_id,
            })
        }

        Err(err) => Ok(grpc_api_types::payouts::PayoutMethodEligibilityResponse {
            merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
            payout_status: Some(
                grpc_api_types::payouts::payout_enums::PayoutStatus::NotPermitted as i32,
            ),
            // A refused payee yields no payout id to act on.
            connector_payout_id: None,
            payout_eligible: Some(false),
            connector_metadata: None,
            connector_eligibility_reference_id: err.connector_transaction_id.clone(),
            error: Some(grpc_api_types::payouts::ErrorInfo {
                unified_details: None,
                connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                    code: Some(err.code.clone()),
                    message: Some(err.message.clone()),
                    reason: err.reason.clone(),
                    connector_transaction_id: err.connector_transaction_id.clone(),
                    status: None,
                }),
                issuer_details: None,
            }),
            status_code: u32::from(err.status_code),
        }),
    }
}

pub fn generate_payout_enroll_disburse_account_response<T: PaymentMethodDataTypes>(
    router_data_v2: RouterDataV2<
        crate::connector_flow::PayoutEnrollDisburseAccount,
        super::payouts_types::PayoutFlowData,
        super::payouts_types::PayoutEnrollDisburseAccountRequest<T>,
        super::payouts_types::PayoutEnrollDisburseAccountResponse,
    >,
) -> Result<
    grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountResponse,
    error_stack::Report<crate::errors::ConnectorError>,
> {
    match router_data_v2.response {
        Ok(response) => {
            let payout_status = grpc_api_types::payouts::payout_enums::PayoutStatus::foreign_from(
                response.payout_status,
            ) as i32;
            Ok(
                grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountResponse {
                    merchant_payout_id: response.merchant_payout_id,
                    payout_status: Some(payout_status),
                    connector_payout_id: response.connector_payout_id,
                    error: None,
                    status_code: u32::from(response.status_code),
                },
            )
        }
        Err(err) => Ok(
            grpc_api_types::payouts::PayoutServiceEnrollDisburseAccountResponse {
                merchant_payout_id: Some(router_data_v2.resource_common_data.payout_id),
                payout_status: Some(
                    grpc_api_types::payouts::payout_enums::PayoutStatus::Pending as i32,
                ),
                connector_payout_id: err.connector_transaction_id.clone(),
                error: Some(grpc_api_types::payouts::ErrorInfo {
                    unified_details: None,
                    connector_details: Some(grpc_api_types::payouts::ConnectorErrorDetails {
                        code: Some(err.code.clone()),
                        message: Some(err.message.clone()),
                        reason: err.reason.clone(),
                        connector_transaction_id: err.connector_transaction_id.clone(),
                        status: None,
                    }),
                    issuer_details: None,
                }),
                status_code: u32::from(err.status_code),
            },
        ),
    }
}
