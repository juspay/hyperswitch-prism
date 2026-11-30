use common_enums::{self};
use common_utils::errors::CustomResult;
use domain_types::{
    connector_flow::Authorize,
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, SplitPaymentsDetails,
    },
    payment_method_data::{
        ApplePayPaymentData, BankDebitData, BankRedirectData, BankTransferData, Card,
        CardRedirectData, GiftCardData, GpayTokenizationData, NetworkTokenData, PayLaterData,
        PaymentMethodData, PaymentMethodDataTypes, RawCardNumber, VoucherData, WalletData,
    },
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, ExposeOptionInterface, PeekInterface, Secret};
use serde::Serialize;
use time::{Duration, PrimitiveDateTime};

use crate::connectors::adyen::AdyenRouterData;
use crate::{
    types::ResponseRouterData,
    utils::{self},
};
use domain_types::errors::ConnectorError;
use domain_types::errors::IntegrationError;

use super::*;

pub struct AdyenTestBankNames(String);

impl TryFrom<&common_enums::BankNames> for AdyenTestBankNames {
    type Error = Error;
    fn try_from(bank: &common_enums::BankNames) -> Result<Self, Self::Error> {
        match bank {
            common_enums::BankNames::AbnAmro => Ok(Self("1121".to_string())),
            common_enums::BankNames::AsnBank => Ok(Self("1151".to_string())),
            common_enums::BankNames::Bunq => Ok(Self("1152".to_string())),
            common_enums::BankNames::Ing => Ok(Self("1154".to_string())),
            common_enums::BankNames::Knab => Ok(Self("1155".to_string())),
            common_enums::BankNames::N26 => Ok(Self("1156".to_string())),
            common_enums::BankNames::NationaleNederlanden => Ok(Self("1157".to_string())),
            common_enums::BankNames::Rabobank => Ok(Self("1157".to_string())),
            common_enums::BankNames::Regiobank => Ok(Self("1158".to_string())),
            common_enums::BankNames::Revolut => Ok(Self("1159".to_string())),
            common_enums::BankNames::SnsBank => Ok(Self("1159".to_string())),
            common_enums::BankNames::TriodosBank => Ok(Self("1159".to_string())),
            common_enums::BankNames::VanLanschot => Ok(Self("1159".to_string())),
            common_enums::BankNames::Yoursafe => Ok(Self("1159".to_string())),
            common_enums::BankNames::BankAustria => {
                Ok(Self("e6819e7a-f663-414b-92ec-cf7c82d2f4e5".to_string()))
            }
            common_enums::BankNames::BawagPskAg => {
                Ok(Self("ba7199cc-f057-42f2-9856-2378abf21638".to_string()))
            }
            common_enums::BankNames::Dolomitenbank => {
                Ok(Self("d5d5b133-1c0d-4c08-b2be-3c9b116dc326".to_string()))
            }
            common_enums::BankNames::EasybankAg => {
                Ok(Self("eff103e6-843d-48b7-a6e6-fbd88f511b11".to_string()))
            }
            common_enums::BankNames::ErsteBankUndSparkassen => {
                Ok(Self("3fdc41fc-3d3d-4ee3-a1fe-cd79cfd58ea3".to_string()))
            }
            common_enums::BankNames::HypoTirolBankAg => {
                Ok(Self("6765e225-a0dc-4481-9666-e26303d4f221".to_string()))
            }
            common_enums::BankNames::PosojilnicaBankEGen => {
                Ok(Self("65ef4682-4944-499f-828f-5d74ad288376".to_string()))
            }
            common_enums::BankNames::RaiffeisenBankengruppeOsterreich => {
                Ok(Self("ee9fc487-ebe0-486c-8101-17dce5141a67".to_string()))
            }
            common_enums::BankNames::SchoellerbankAg => {
                Ok(Self("1190c4d1-b37a-487e-9355-e0a067f54a9f".to_string()))
            }
            common_enums::BankNames::SpardaBankWien => {
                Ok(Self("8b0bfeea-fbb0-4337-b3a1-0e25c0f060fc".to_string()))
            }
            common_enums::BankNames::VolksbankGruppe => {
                Ok(Self("e2e97aaa-de4c-4e18-9431-d99790773433".to_string()))
            }
            common_enums::BankNames::VolkskreditbankAg => {
                Ok(Self("4a0a975b-0594-4b40-9068-39f77b3a91f9".to_string()))
            }
            _ => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    From<&RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>>
    for AdyenShopperInteraction
{
    fn from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Self {
        shopper_interaction(item.request.off_session, &item.request.payment_channel)
    }
}

fn get_amount_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &AdyenRouterData<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        T,
    >,
) -> Amount {
    Amount {
        currency: item.router_data.request.currency,
        value: item.router_data.request.money.amount().to_owned(),
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(&NetworkTokenData, Option<Secret<String>>)> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(
        (token_data, card_holder_name): (&NetworkTokenData, Option<Secret<String>>),
    ) -> Result<Self, Self::Error> {
        let adyen_network_token = AdyenNetworkTokenData {
            number: token_data.get_network_token(),
            expiry_month: token_data.get_network_token_expiry_month(),
            expiry_year: token_data.get_expiry_year_4_digit(),
            holder_name: card_holder_name,
            brand: None,                     // Only required for NTI mandate payments
            network_payment_reference: None, // Only for mandate payments
        };
        Ok(Self::NetworkToken(Box::new(adyen_network_token)))
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &VoucherData,
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    )> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(
        (voucher_data, item): (
            &VoucherData,
            &RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        ),
    ) -> Result<Self, Self::Error> {
        match voucher_data {
            VoucherData::Boleto(_) => Ok(Self::BoletoBancario),
            VoucherData::Alfamart(_) => Ok(Self::Alfamart(Box::new(DokuBankData::try_from(item)?))),
            VoucherData::Indomaret(_) => {
                Ok(Self::Indomaret(Box::new(DokuBankData::try_from(item)?)))
            }
            VoucherData::Oxxo => Ok(Self::Oxxo),
            VoucherData::SevenEleven(_) => {
                Ok(Self::SevenEleven(Box::new(JCSVoucherData::try_from(item)?)))
            }
            VoucherData::Lawson(_) => Ok(Self::Lawson(Box::new(JCSVoucherData::try_from(item)?))),
            VoucherData::MiniStop(_) => {
                Ok(Self::MiniStop(Box::new(JCSVoucherData::try_from(item)?)))
            }
            VoucherData::FamilyMart(_) => {
                Ok(Self::FamilyMart(Box::new(JCSVoucherData::try_from(item)?)))
            }
            VoucherData::Seicomart(_) => {
                Ok(Self::Seicomart(Box::new(JCSVoucherData::try_from(item)?)))
            }
            VoucherData::PayEasy(_) => Ok(Self::PayEasy(Box::new(JCSVoucherData::try_from(item)?))),
            VoucherData::Efecty
            | VoucherData::PagoEfectivo
            | VoucherData::RedCompra
            | VoucherData::RedPagos => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for JCSVoucherData
{
    type Error = Error;
    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            first_name: item.resource_common_data.get_billing_first_name()?,
            last_name: item.resource_common_data.get_optional_billing_last_name(),
            shopper_email: item.resource_common_data.get_billing_email()?,
            telephone_number: item.resource_common_data.get_billing_phone_number()?,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&GiftCardData> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(gift_card_data: &GiftCardData) -> Result<Self, Self::Error> {
        match gift_card_data {
            GiftCardData::PaySafeCard {} => Ok(Self::PaySafeCard),
            GiftCardData::Givex(givex_data) => {
                let gift_card_pm = AdyenGiftCardData {
                    brand: GiftCardBrand::Givex,
                    number: givex_data.number.clone(),
                    cvc: givex_data.cvc.clone(),
                };
                Ok(Self::AdyenGiftCard(Box::new(gift_card_pm)))
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankRedirectData,
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    )> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(
        (bank_redirect_data, item): (
            &BankRedirectData,
            &RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        ),
    ) -> Result<Self, Self::Error> {
        match bank_redirect_data {
            BankRedirectData::BancontactCard {
                card_number,
                card_exp_month,
                card_exp_year,
                ..
            } => {
                let card_holder_name = item.resource_common_data.get_optional_billing_full_name();
                let card_num = card_number
                    .as_ref()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "bancontact_card.card_number",
                        context: Default::default(),
                    })?
                    .clone();
                let raw_card_number = RawCardNumber(card_num);
                Ok(Self::BancontactCard(Box::new(AdyenCard {
                    number: raw_card_number,
                    expiry_month: card_exp_month
                        .as_ref()
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "bancontact_card.card_exp_month",
                            context: Default::default(),
                        })?
                        .clone(),
                    expiry_year: card_exp_year
                        .as_ref()
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "bancontact_card.card_exp_year",
                            context: Default::default(),
                        })?
                        .clone(),
                    holder_name: card_holder_name,
                    cvc: None,
                    brand: Some(CardBrand::Bcmc),
                    network_payment_reference: None,
                })))
            }
            BankRedirectData::Bizum { .. } => Ok(Self::Bizum),
            BankRedirectData::Blik { blik_code } => Ok(Self::Blik(Box::new(BlikRedirectionData {
                blik_code: blik_code
                    .clone()
                    .ok_or(IntegrationError::MissingRequiredField {
                        field_name: "blik_code",
                        context: Default::default(),
                    })?,
            }))),
            BankRedirectData::Eps { bank_name, .. } => {
                Ok(Self::Eps(Box::new(BankRedirectionWithIssuer {
                    issuer: Some(
                        AdyenTestBankNames::try_from(&bank_name.ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "eps.bank_name",
                                context: Default::default(),
                            },
                        )?)?
                        .0,
                    ),
                })))
            }
            BankRedirectData::Ideal { .. } => Ok(Self::Ideal),
            BankRedirectData::OnlineBankingCzechRepublic { issuer } => Ok(
                Self::OnlineBankingCzechRepublic(Box::new(OnlineBankingCzechRepublicData {
                    issuer: OnlineBankingCzechRepublicBanks::try_from(issuer)?,
                })),
            ),
            BankRedirectData::OnlineBankingFinland { .. } => Ok(Self::OnlineBankingFinland),
            BankRedirectData::OnlineBankingPoland { issuer } => Ok(Self::OnlineBankingPoland(
                Box::new(OnlineBankingPolandData {
                    issuer: OnlineBankingPolandBanks::try_from(issuer)?,
                }),
            )),
            BankRedirectData::OnlineBankingSlovakia { issuer } => Ok(Self::OnlineBankingSlovakia(
                Box::new(OnlineBankingSlovakiaData {
                    issuer: OnlineBankingSlovakiaBanks::try_from(issuer)?,
                }),
            )),
            BankRedirectData::OnlineBankingFpx { issuer } => {
                Ok(Self::OnlineBankingFpx(Box::new(OnlineBankingFpxData {
                    issuer: OnlineBankingFpxIssuer::try_from(issuer)?,
                })))
            }
            BankRedirectData::OnlineBankingThailand { issuer } => Ok(Self::OnlineBankingThailand(
                Box::new(OnlineBankingThailandData {
                    issuer: OnlineBankingThailandIssuer::try_from(issuer)?,
                }),
            )),
            BankRedirectData::OpenBankingUk { issuer, .. } => {
                Ok(Self::OpenBankingUK(Box::new(OpenBankingUKData {
                    issuer: match issuer {
                        Some(bank_name) => Some(OpenBankingUKIssuer::try_from(bank_name)?),
                        None => None,
                    },
                })))
            }
            BankRedirectData::Trustly { .. } => Ok(Self::Trustly),
            BankRedirectData::Giropay { .. }
            | BankRedirectData::BancontactIntent { .. }
            | BankRedirectData::BancontactQr { .. }
            | BankRedirectData::Eft { .. }
            | BankRedirectData::Interac { .. }
            | BankRedirectData::LocalBankRedirect {}
            | BankRedirectData::Przelewy24 { .. }
            | BankRedirectData::Sofort { .. }
            | BankRedirectData::OpenBanking { .. }
            | BankRedirectData::Netbanking { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
        }
    }
}

// TryFrom implementation for extracting DokuBankData from router data
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    > for DokuBankData
{
    type Error = Error;
    fn try_from(
        item: &RouterDataV2<
            Authorize,
            PaymentFlowData,
            PaymentsAuthorizeData<T>,
            PaymentsResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let first_name = item.resource_common_data.get_billing_first_name()?;
        let last_name = item.resource_common_data.get_optional_billing_last_name();
        let shopper_email = item.resource_common_data.get_billing_email()?;
        Ok(Self {
            first_name,
            last_name,
            shopper_email,
        })
    }
}

// TryFrom implementation for converting BankTransferData to AdyenPaymentMethod
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankTransferData,
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    )> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(
        (bank_transfer_data, item): (
            &BankTransferData,
            &RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        ),
    ) -> Result<Self, Self::Error> {
        match bank_transfer_data {
            BankTransferData::PermataBankTransfer {} => Ok(Self::PermataBankTransfer(Box::new(
                DokuBankData::try_from(item)?,
            ))),
            BankTransferData::BcaBankTransfer {} => Ok(Self::BcaBankTransfer(Box::new(
                DokuBankData::try_from(item)?,
            ))),
            BankTransferData::BniVaBankTransfer {} => {
                Ok(Self::BniVa(Box::new(DokuBankData::try_from(item)?)))
            }
            BankTransferData::BriVaBankTransfer {} => {
                Ok(Self::BriVa(Box::new(DokuBankData::try_from(item)?)))
            }
            BankTransferData::CimbVaBankTransfer {} => {
                Ok(Self::CimbVa(Box::new(DokuBankData::try_from(item)?)))
            }
            BankTransferData::DanamonVaBankTransfer {} => {
                Ok(Self::DanamonVa(Box::new(DokuBankData::try_from(item)?)))
            }
            BankTransferData::MandiriVaBankTransfer {} => {
                Ok(Self::MandiriVa(Box::new(DokuBankData::try_from(item)?)))
            }
            BankTransferData::Pix { .. } => Ok(Self::Pix),
            BankTransferData::AchBankTransfer {}
            | BankTransferData::SepaBankTransfer {}
            | BankTransferData::BacsBankTransfer {}
            | BankTransferData::MultibancoBankTransfer {}
            | BankTransferData::Pse {}
            | BankTransferData::LocalBankTransfer { .. }
            | BankTransferData::InstantBankTransfer {}
            | BankTransferData::IndonesianBankTransfer { .. }
            | BankTransferData::InstantBankTransferFinland {}
            | BankTransferData::InstantBankTransferPoland {} => {
                Err(IntegrationError::NotImplemented(
                    utils::get_unimplemented_payment_method_error_message("Adyen"),
                    Default::default(),
                )
                .into())
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<&CardRedirectData> for AdyenPaymentMethod<T>
{
    type Error = Error;

    fn try_from(card_redirect_data: &CardRedirectData) -> Result<Self, Self::Error> {
        match card_redirect_data {
            CardRedirectData::Knet {} => Ok(Self::Knet),
            CardRedirectData::Benefit {} => Ok(Self::Benefit),
            CardRedirectData::MomoAtm {} => Ok(Self::MomoAtm),
            CardRedirectData::CardRedirect {} => Err(IntegrationError::NotImplemented(
                ("payment_method").into(),
                Default::default(),
            )
            .into()),
            CardRedirectData::Webpay {} => Err(IntegrationError::NotImplemented(
                ("payment_method").into(),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &BankDebitData,
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
    )> for AdyenPaymentMethod<T>
{
    type Error = Error;
    fn try_from(
        (bank_debit_data, item): (
            &BankDebitData,
            &RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
        ),
    ) -> Result<Self, Self::Error> {
        match bank_debit_data {
            BankDebitData::AchBankDebit {
                account_number,
                routing_number,
                ..
            } => Ok(Self::AchDirectDebit(Box::new(AchDirectDebitData {
                bank_account_number: account_number.clone(),
                bank_location_id: routing_number.clone(),
                owner_name: item.resource_common_data.get_billing_full_name()?,
            }))),
            BankDebitData::SepaBankDebit { iban, .. } => {
                Ok(Self::SepaDirectDebit(Box::new(SepaDirectDebitData {
                    owner_name: item.resource_common_data.get_billing_full_name()?,
                    iban_number: iban.clone(),
                })))
            }
            BankDebitData::BacsBankDebit {
                account_number,
                sort_code,
                ..
            } => {
                let testing_data = item
                    .request
                    .get_connector_testing_data()
                    .map(AdyenTestingData::try_from)
                    .transpose()?;
                let test_holder_name = testing_data.and_then(|test_data| test_data.holder_name);
                Ok(Self::BacsDirectDebit(Box::new(BacsDirectDebitData {
                    bank_account_number: account_number.clone(),
                    bank_location_id: sort_code.clone(),
                    holder_name: test_holder_name
                        .unwrap_or(item.resource_common_data.get_billing_full_name()?),
                })))
            }
            BankDebitData::BecsBankDebit { .. }
            | BankDebitData::SepaGuaranteedBankDebit { .. }
            | BankDebitData::EftBankDebit { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        &PayLaterData,
    )> for AdyenPaymentMethod<T>
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        (router_data, pay_later_data): (
            &RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            &PayLaterData,
        ),
    ) -> Result<Self, Self::Error> {
        match pay_later_data {
            PayLaterData::KlarnaRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data.resource_common_data.customer_id.clone().ok_or(
                    IntegrationError::MissingRequiredField {
                        field_name: "customer_id",
                        context: Default::default(),
                    },
                )?;
                router_data
                    .resource_common_data
                    .get_billing_country()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.country",
                        context: Default::default(),
                    })?;
                Ok(Self::Klarna)
            }
            PayLaterData::KlarnaSdk { token } => {
                if token.peek().is_empty() {
                    return Err(IntegrationError::MissingRequiredField {
                        field_name: "token",
                        context: Default::default(),
                    }
                    .into());
                }
                Ok(Self::Klarna)
            }
            PayLaterData::AffirmRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_full_name()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.full_name",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_phone_number()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.phone",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.address",
                        context: Default::default(),
                    })?;
                Ok(Self::AdyenAffirm)
            }
            PayLaterData::AfterpayClearpayRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_full_name()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.full_name",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.address",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_shipping_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "shipping.address",
                        context: Default::default(),
                    })?;
                let country = router_data
                    .resource_common_data
                    .get_billing_country()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.country",
                        context: Default::default(),
                    })?;
                match country {
                    common_enums::CountryAlpha2::IT
                    | common_enums::CountryAlpha2::FR
                    | common_enums::CountryAlpha2::ES
                    | common_enums::CountryAlpha2::GB => Ok(Self::ClearPay),
                    _ => Ok(Self::AfterPay),
                }
            }
            PayLaterData::PayBrightRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_full_name()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.full_name",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_phone_number()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.phone",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.address",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_shipping_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "shipping.address",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_country()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.country",
                        context: Default::default(),
                    })?;
                Ok(Self::PayBright)
            }
            PayLaterData::WalleyRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_phone_number()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.phone",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                Ok(Self::Walley)
            }
            PayLaterData::AlmaRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_phone_number()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.phone",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.address",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_shipping_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "shipping.address",
                        context: Default::default(),
                    })?;
                Ok(Self::AlmaPayLater)
            }
            PayLaterData::TamaraRedirect { .. } => Err(IntegrationError::NotImplemented(
                utils::get_unimplemented_payment_method_error_message("Adyen"),
                Default::default(),
            )
            .into()),
            PayLaterData::AtomeRedirect { .. } => {
                router_data
                    .resource_common_data
                    .get_billing_email()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.email",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_full_name()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.full_name",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_phone_number()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.phone",
                        context: Default::default(),
                    })?;
                router_data
                    .resource_common_data
                    .get_billing_address()
                    .change_context(IntegrationError::MissingRequiredField {
                        field_name: "billing.address",
                        context: Default::default(),
                    })?;

                Ok(Self::Atome)
            }
        }
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &Card<T>,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &Card<T>,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, card_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;

        let return_url = item.router_data.request.get_router_return_url()?;

        let billing_address =
            get_address_info(item.router_data.resource_common_data.get_optional_billing())
                .and_then(Result::ok);

        let testing_data = item
            .router_data
            .request
            .get_connector_testing_data()
            .map(AdyenTestingData::try_from)
            .transpose()?;
        let test_holder_name = testing_data.and_then(|test_data| test_data.holder_name);
        let card_holder_name = test_holder_name.or(item
            .router_data
            .resource_common_data
            .get_optional_billing_full_name());

        let additional_data = get_additional_data(&item.router_data)?;

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());
        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        let country_code =
            get_country_code(item.router_data.resource_common_data.get_optional_billing());

        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((card_data, card_holder_name))?,
        ));

        let mpi_data =
            if let Some(auth_data) = item.router_data.request.authentication_data.as_ref() {
                let (cavv_algorithm, challenge_cancel, risk_score) =
                    match &item.router_data.request.payment_method_data {
                        PaymentMethodData::Card(card)
                            if matches!(
                                card.card_network,
                                Some(common_enums::CardNetwork::CartesBancaires)
                            ) =>
                        {
                            let cartes_params = auth_data
                                .network_params
                                .as_ref()
                                .and_then(|net| net.cartes_bancaires.as_ref());

                            (
                                cartes_params.as_ref().map(|cb| cb.cavv_algorithm.clone()),
                                cartes_params.as_ref().map(|cb| cb.cb_exemption.clone()),
                                cartes_params.as_ref().map(|cb| cb.cb_score.to_string()),
                            )
                        }
                        _ => (None, None, None),
                    };

                Some(AdyenMpiData {
                    directory_response: auth_data.trans_status.clone().ok_or(
                        IntegrationError::MissingRequiredField {
                            field_name: "three_ds_data.trans_status",
                            context: Default::default(),
                        },
                    )?,
                    authentication_response: auth_data.trans_status.clone().ok_or(
                        IntegrationError::MissingRequiredField {
                            field_name: "three_ds_data.trans_status",
                            context: Default::default(),
                        },
                    )?,
                    cavv: auth_data.cavv.clone(),
                    token_authentication_verification_value: None,
                    eci: auth_data.eci.clone(),
                    ds_trans_id: auth_data.ds_trans_id.clone(),
                    three_ds_version: auth_data.message_version.clone(),
                    cavv_algorithm,
                    challenge_cancel,
                    risk_score,
                })
            } else {
                None
            };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data,
            mpi_data,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            shopper_name: get_shopper_name(
                item.router_data.resource_common_data.get_optional_billing(),
            ),
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            )
            .and_then(Result::ok),
            country_code,
            line_items: None,
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &WalletData,
    )> for AdyenPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &WalletData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, wallet_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((wallet_data, &item.router_data.resource_common_data))?,
        ));
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;
        let return_url = item.router_data.request.get_router_return_url()?;
        let additional_data = get_additional_data(&item.router_data)?;

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        // Platform merchants settle wallet payments through the same store/splits as cards, so
        // resolve them exactly like the Card arm does. Leaving them out makes Adyen reject the
        // payment with 905_1/905_2 ("could not find an acquirer account ...").
        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };
        let mpi_data = match wallet_data {
            WalletData::ApplePay(apple_data) => {
                if let ApplePayPaymentData::Decrypted(decrypt_data) = &apple_data.payment_data {
                    Some(AdyenMpiData {
                        directory_response: common_enums::TransactionStatus::Success,
                        authentication_response: common_enums::TransactionStatus::Success,
                        cavv: Some(decrypt_data.payment_data.online_payment_cryptogram.clone()),
                        token_authentication_verification_value: None,
                        eci: decrypt_data.payment_data.eci_indicator.clone(),
                        ds_trans_id: None,
                        three_ds_version: None,
                        challenge_cancel: None,
                        risk_score: None,
                        cavv_algorithm: None,
                    })
                } else {
                    None
                }
            }
            WalletData::GooglePay(gpay_data) => {
                if let GpayTokenizationData::Decrypted(decrypt_data) = &gpay_data.tokenization_data
                {
                    match (
                        decrypt_data.cryptogram.clone(),
                        decrypt_data.eci_indicator.clone(),
                    ) {
                        (Some(cryptogram), Some(eci_indicator)) => Some(AdyenMpiData {
                            directory_response: common_enums::TransactionStatus::Success,
                            authentication_response: common_enums::TransactionStatus::Success,
                            cavv: Some(cryptogram),
                            token_authentication_verification_value: None,
                            eci: Some(eci_indicator),
                            ds_trans_id: None,
                            three_ds_version: None,
                            challenge_cancel: None,
                            risk_score: None,
                            cavv_algorithm: None,
                        }),
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data,
            mpi_data,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            shopper_name: None,
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address: get_address_info(
                item.router_data
                    .resource_common_data
                    .address
                    .get_payment_billing(),
            )
            .and_then(Result::ok),
            delivery_address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            )
            .and_then(Result::ok),
            country_code: None,
            line_items: None,
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: item
                .router_data
                .request
                .billing_descriptor
                .clone()
                .and_then(|descriptor| descriptor.statement_descriptor),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &BankRedirectData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &BankRedirectData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, bank_redirect_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;
        let browser_info = get_browser_info(&item.router_data)?;
        let additional_data = get_additional_data(&item.router_data)?;
        let return_url = item.router_data.request.get_router_return_url()?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((bank_redirect_data, &item.router_data))?,
        ));
        let (shopper_locale, country) = get_redirect_extra_details(&item.router_data)?;
        let billing_address = get_address_info(
            item.router_data
                .resource_common_data
                .address
                .get_payment_billing(),
        )
        .and_then(Result::ok);
        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());

        // Split payments not currently handled for bank transfers
        let store = adyen_metadata.store.clone();
        let splits = None;
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();

        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();
        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info,
            additional_data,
            mpi_data: None,
            telephone_number,
            shopper_name: None,
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale,
            social_security_number: None,
            billing_address,
            delivery_address,
            country_code: country,
            line_items: Some(get_line_items(&item)),
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: item
                .router_data
                .request
                .billing_descriptor
                .clone()
                .and_then(|descriptor| descriptor.statement_descriptor),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &BankDebitData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &BankDebitData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, bank_debit_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;
        let return_url = item.router_data.request.get_router_return_url()?;

        let billing_address =
            get_address_info(item.router_data.resource_common_data.get_optional_billing())
                .and_then(Result::ok);

        let additional_data = get_additional_data(&item.router_data)?;

        let adyen_metadata = get_adyen_metadata(
            item.router_data
                .request
                .metadata
                .clone()
                .map(|secret| secret.expose()),
        );
        let store = adyen_metadata.store.clone();
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        let country_code =
            get_country_code(item.router_data.resource_common_data.get_optional_billing());

        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((bank_debit_data, &item.router_data))?,
        ));

        // For ACH bank debit, override state_or_province with state code (e.g., "CA" instead of "California")
        let billing_address = match bank_debit_data {
            BankDebitData::AchBankDebit { .. } => billing_address.map(|mut addr| {
                addr.state_or_province = item
                    .router_data
                    .resource_common_data
                    .get_optional_billing()
                    .and_then(|b| b.address.as_ref())
                    .and_then(|address| address.to_state_code_as_optional().ok().flatten())
                    .or(addr.state_or_province);
                addr
            }),
            BankDebitData::SepaBankDebit { .. }
            | BankDebitData::BacsBankDebit { .. }
            | BankDebitData::SepaGuaranteedBankDebit { .. }
            | BankDebitData::BecsBankDebit { .. }
            | BankDebitData::EftBankDebit { .. } => billing_address,
        };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data,
            mpi_data: None,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            shopper_name: None,
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            )
            .and_then(Result::ok),
            country_code,
            line_items: None,
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: item
                .router_data
                .request
                .billing_descriptor
                .clone()
                .and_then(|descriptor| descriptor.statement_descriptor),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits: None,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

// TryFrom implementation for converting BankTransferData to AdyenPaymentRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &BankTransferData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &BankTransferData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, bank_transfer_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let return_url = item.router_data.request.get_router_return_url()?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((bank_transfer_data, &item.router_data))?,
        ));
        let billing_address = get_address_info(
            item.router_data
                .resource_common_data
                .address
                .get_payment_billing(),
        )
        .and_then(Result::ok);
        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());

        // Split payments not currently handled for bank transfers
        let store = adyen_metadata.store.clone();
        let splits = None;
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();

        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();

        // Extract Pix-specific fields (session_validity and social_security_number)
        // This aligns with Hyperswitch implementation for Adyen Pix payments
        let (session_validity, social_security_number) = match bank_transfer_data {
            BankTransferData::Pix {
                cpf,
                cnpj,
                expiry_date,
                ..
            } => {
                // Validate expiry_date doesn't exceed 5 days from now (Adyen requirement)
                expiry_date
                    .map(|expiry| -> CustomResult<(), IntegrationError> {
                        let now = common_utils::date_time::now().assume_utc();
                        let max_expiry = now + Duration::days(5);
                        let max_expiry_primitive =
                            PrimitiveDateTime::new(max_expiry.date(), max_expiry.time());

                        if expiry > max_expiry_primitive {
                            Err(IntegrationError::InvalidDataFormat {
                                field_name: "expiry_date cannot be more than 5 days from now",
                                context: Default::default(),
                            }
                            .into())
                        } else {
                            Ok(())
                        }
                    })
                    .transpose()?;

                // Use CPF or CNPJ as social security number (Brazilian tax ID)
                (*expiry_date, cpf.clone().or_else(|| cnpj.clone()))
            }
            _ => (None, None),
        };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model: None,
            browser_info: None,
            additional_data: None,
            mpi_data: None,
            telephone_number,
            shopper_name: None,
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number,
            billing_address,
            delivery_address,
            country_code: None,
            line_items: None,
            shopper_reference: None,
            store_payment_method: None,
            channel: None,
            shopper_statement: item
                .router_data
                .request
                .billing_descriptor
                .clone()
                .and_then(|descriptor| descriptor.statement_descriptor),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

// TryFrom implementation for converting CardRedirectData to AdyenPaymentRequest
impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &CardRedirectData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &CardRedirectData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, card_redirect_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let return_url = item.router_data.request.get_router_return_url()?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from(card_redirect_data)?,
        ));
        let billing_address =
            get_address_info(item.router_data.resource_common_data.get_optional_billing())
                .and_then(Result::ok);
        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());

        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();

        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();
        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model: None,
            browser_info: None,
            additional_data: None,
            mpi_data: None,
            telephone_number,
            shopper_name: get_shopper_name(
                item.router_data.resource_common_data.get_optional_billing(),
            ),
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address,
            country_code: None,
            line_items: None,
            shopper_reference: None,
            store_payment_method: None,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .expose_option()
                .map(|value| Secret::new(filter_adyen_metadata(value))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &GiftCardData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &GiftCardData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, gift_card_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from(gift_card_data)?,
        ));
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let return_url = item.router_data.request.get_router_return_url()?;

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        let billing_address = get_address_info(
            item.router_data
                .resource_common_data
                .address
                .get_payment_billing(),
        )
        .and_then(Result::ok);
        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model: None,
            browser_info: None,
            additional_data: None,
            mpi_data: None,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            shopper_name: None,
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address,
            country_code: None,
            line_items: None,
            shopper_reference: None,
            store_payment_method: None,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store: None,
            splits: None,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &NetworkTokenData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &NetworkTokenData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, token_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;

        let return_url = item.router_data.request.get_router_return_url()?;

        let billing_address =
            get_address_info(item.router_data.resource_common_data.get_optional_billing())
                .and_then(Result::ok);

        let card_holder_name = item
            .router_data
            .resource_common_data
            .get_optional_billing_full_name();

        let additional_data = get_additional_data(&item.router_data)?;

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());
        let store = adyen_metadata.store.clone();
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        let country_code =
            get_country_code(item.router_data.resource_common_data.get_optional_billing());

        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((token_data, card_holder_name))?,
        ));

        // Cryptogram is REQUIRED for network token payments
        let cryptogram =
            token_data
                .get_cryptogram()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "network_token_data.token_cryptogram",
                    context: Default::default(),
                })?;

        let mpi_data = Some(AdyenMpiData {
            directory_response: common_enums::TransactionStatus::Success,
            authentication_response: common_enums::TransactionStatus::Success,
            cavv: None,
            token_authentication_verification_value: Some(cryptogram),
            // The token's own ECI (network-specific, e.g. Visa 05); "02" only as a fallback.
            eci: Some(token_data.eci.clone().unwrap_or_else(|| "02".to_string())),
            ds_trans_id: None,
            three_ds_version: None,
            challenge_cancel: None,
            risk_score: None,
            cavv_algorithm: None,
        });

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data,
            mpi_data,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_optional_billing_phone_number(),
            shopper_name: get_shopper_name(
                item.router_data.resource_common_data.get_optional_billing(),
            ),
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address: get_address_info(
                item.router_data
                    .resource_common_data
                    .get_optional_shipping(),
            )
            .and_then(Result::ok),
            country_code,
            line_items: None,
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits: None,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &PayLaterData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &PayLaterData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, pay_later_data) = value;
        let payment_method = AdyenPaymentMethod::try_from((&item.router_data, pay_later_data))?;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let return_url = item.router_data.request.get_router_return_url()?;
        let additional_data = get_additional_data(&item.router_data)?;
        let payment_method_wrapper = PaymentMethod::AdyenPaymentMethod(Box::new(payment_method));
        let billing_address = get_address_info(
            item.router_data
                .resource_common_data
                .address
                .get_payment_billing(),
        )
        .and_then(Result::ok);
        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());

        let country_code =
            get_country_code(item.router_data.resource_common_data.get_optional_billing());

        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;

        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method: payment_method_wrapper,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data,
            mpi_data: None,
            telephone_number: item
                .router_data
                .resource_common_data
                .get_billing_phone_number()
                .ok(),
            shopper_name: get_shopper_name(
                item.router_data.resource_common_data.get_optional_billing(),
            ),
            shopper_email: item
                .router_data
                .resource_common_data
                .get_optional_billing_email(),
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number: None,
            billing_address,
            delivery_address,
            country_code,
            line_items: Some(get_line_items(&item)),
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint: adyen_metadata.device_fingerprint.clone(),
            platform_chargeback_logic: adyen_metadata.platform_chargeback_logic.clone(),
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<(
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
        &VoucherData,
    )> for AdyenPaymentRequest<T>
{
    type Error = Error;
    fn try_from(
        value: (
            AdyenRouterData<
                RouterDataV2<
                    Authorize,
                    PaymentFlowData,
                    PaymentsAuthorizeData<T>,
                    PaymentsResponseData,
                >,
                T,
            >,
            &VoucherData,
        ),
    ) -> Result<Self, Self::Error> {
        let (item, voucher_data) = value;
        let amount = get_amount_data(&item);
        let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
        let payment_method = PaymentMethod::AdyenPaymentMethod(Box::new(
            AdyenPaymentMethod::try_from((voucher_data, &item.router_data))?,
        ));
        let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
        let return_url = item.router_data.request.get_router_return_url()?;

        let social_security_number = get_social_security_number(voucher_data);

        let adyen_metadata =
            get_adyen_metadata(item.router_data.request.metadata.clone().expose_option());
        let device_fingerprint = adyen_metadata.device_fingerprint.clone();
        let platform_chargeback_logic = adyen_metadata.platform_chargeback_logic.clone();
        let billing_address = get_address_info(
            item.router_data
                .resource_common_data
                .address
                .get_payment_billing(),
        )
        .and_then(Result::ok);
        let delivery_address = get_address_info(
            item.router_data
                .resource_common_data
                .get_optional_shipping(),
        )
        .and_then(Result::ok);

        let shopper_name =
            get_shopper_name(item.router_data.resource_common_data.get_optional_billing());
        let shopper_email = item
            .router_data
            .resource_common_data
            .get_optional_billing_email();
        let telephone_number = item
            .router_data
            .resource_common_data
            .get_optional_billing_phone_number();
        let (recurring_processing_model, store_payment_method, shopper_reference) =
            get_recurring_processing_model(&item.router_data)?;
        let (store, splits) = match item.router_data.request.split_payments.as_ref() {
            Some(SplitPaymentsDetails::AdyenSplitPayment(adyen_split_payment)) => {
                get_adyen_split_request(adyen_split_payment, item.router_data.request.currency)
            }
            _ => (adyen_metadata.store.clone(), None),
        };

        Ok(Self {
            amount,
            merchant_account: auth_type.merchant_account,
            payment_method,
            reference: item
                .router_data
                .resource_common_data
                .connector_request_reference_id
                .clone(),
            return_url,
            shopper_interaction,
            recurring_processing_model,
            browser_info: get_browser_info(&item.router_data)?,
            additional_data: get_additional_data(&item.router_data)?,
            mpi_data: None,
            telephone_number,
            shopper_name,
            shopper_email,
            shopper_locale: item.router_data.request.locale.clone(),
            social_security_number,
            billing_address,
            delivery_address,
            country_code: None,
            line_items: None,
            shopper_reference,
            store_payment_method,
            channel: None,
            shopper_statement: get_shopper_statement(&item.router_data),
            shopper_ip: item.router_data.request.get_ip_address_as_optional(),
            merchant_order_reference: item.router_data.request.merchant_order_id.clone(),
            store,
            splits,
            device_fingerprint,
            metadata: item
                .router_data
                .request
                .metadata
                .clone()
                .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
            platform_chargeback_logic,
            session_validity: None,
            application_info: get_application_info(
                item.router_data
                    .request
                    .partner_merchant_identifier_details
                    .as_ref(),
            ),
        })
    }
}

/// Validates social_security_number (Brazilian social security number) for Boleto
/// Rules: exactly 11 digits (0-9)
fn is_valid_social_security_number(social_security_number: &str) -> bool {
    match (
        social_security_number.len() == 11,
        social_security_number.chars().all(|c| c.is_ascii_digit()),
    ) {
        (false, _) => {
            tracing::warn!(
                "Invalid social_security_number: must be exactly 11
  digits, got {}",
                social_security_number.len()
            );
            false
        }
        (_, false) => {
            tracing::warn!(
                "Invalid social_security_number: must contain
   only digits (0-9)"
            );
            false
        }
        (true, true) => true,
    }
}

fn get_social_security_number(voucher_data: &VoucherData) -> Option<Secret<String>> {
    match voucher_data {
        VoucherData::Boleto(boleto_data) => match &boleto_data.social_security_number {
            Some(social_security_number)
                if is_valid_social_security_number(social_security_number.peek()) =>
            {
                Some(social_security_number.clone())
            }
            _ => None,
        },
        VoucherData::Alfamart { .. }
        | VoucherData::Indomaret { .. }
        | VoucherData::Efecty
        | VoucherData::PagoEfectivo
        | VoucherData::RedCompra
        | VoucherData::RedPagos
        | VoucherData::Oxxo
        | VoucherData::SevenEleven { .. }
        | VoucherData::Lawson { .. }
        | VoucherData::MiniStop { .. }
        | VoucherData::FamilyMart { .. }
        | VoucherData::Seicomart { .. }
        | VoucherData::PayEasy { .. } => None,
    }
}

fn get_redirect_extra_details<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
) -> CustomResult<(Option<String>, Option<common_enums::CountryAlpha2>), IntegrationError> {
    match &item.request.payment_method_data {
        PaymentMethodData::BankRedirect(
            BankRedirectData::Trustly { .. } | BankRedirectData::OpenBankingUk { .. },
        ) => {
            let country = item
                .resource_common_data
                .address
                .get_payment_billing()
                .and_then(|billing| billing.address.as_ref())
                .and_then(|addr| addr.country);
            Ok((
                item.request.get_optional_language_from_browser_info(),
                country,
            ))
        }
        _ => Ok((None, None)),
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<
        AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    > for AdyenPaymentRequest<T>
{
    type Error = error_stack::Report<IntegrationError>;
    fn try_from(
        item: AdyenRouterData<
            RouterDataV2<
                Authorize,
                PaymentFlowData,
                PaymentsAuthorizeData<T>,
                PaymentsResponseData,
            >,
            T,
        >,
    ) -> Result<Self, Self::Error> {
        let (billing_state_code, delivery_state_code) =
            checkout_v72_state_codes(&item.router_data.resource_common_data)?;

        let mut request = match item
            .router_data
            .request
            .mandate_id
            .to_owned()
            .and_then(|mandate_ids| mandate_ids.mandate_reference_id)
        {
            Some(_mandate_ref) => Err(IntegrationError::NotImplemented(
                ("payment_method").into(),
                Default::default(),
            )
            .into()),
            None => match item.router_data.request.payment_method_data.clone() {
                PaymentMethodData::Card(ref card) => Self::try_from((item, card)),
                PaymentMethodData::CardRedirect(ref card_redirect_data) => {
                    Self::try_from((item, card_redirect_data))
                }
                PaymentMethodData::Wallet(ref wallet_data) => Self::try_from((item, wallet_data)),
                PaymentMethodData::BankRedirect(ref bank_redirect) => {
                    Self::try_from((item, bank_redirect))
                }
                PaymentMethodData::BankTransfer(ref bank_transfer) => {
                    Self::try_from((item, bank_transfer.as_ref()))
                }
                PaymentMethodData::BankDebit(ref bank_debit) => Self::try_from((item, bank_debit)),
                PaymentMethodData::GiftCard(ref gift_card) => {
                    Self::try_from((item, gift_card.as_ref()))
                }
                PaymentMethodData::Voucher(ref voucher_data) => {
                    Self::try_from((item, voucher_data))
                }
                PaymentMethodData::PayLater(ref pay_later_data) => {
                    Self::try_from((item, pay_later_data))
                }
                PaymentMethodData::NetworkToken(ref token_data) => {
                    Self::try_from((item, token_data))
                }
                PaymentMethodData::PaymentMethodToken(token_data) => {
                    let token = token_data.token.clone();

                    let amount = get_amount_data(&item);
                    let auth_type = AdyenAuthType::try_from(&item.router_data.connector_config)?;
                    let shopper_interaction = AdyenShopperInteraction::from(&item.router_data);
                    let (recurring_processing_model, store_payment_method, shopper_reference) =
                        get_recurring_processing_model(&item.router_data)?;
                    let return_url = item.router_data.request.get_router_return_url()?;
                    let billing_address = get_address_info(
                        item.router_data.resource_common_data.get_optional_billing(),
                    )
                    .and_then(Result::ok);
                    let additional_data = get_additional_data(&item.router_data)?;
                    let adyen_metadata = get_adyen_metadata(
                        item.router_data.request.metadata.clone().expose_option(),
                    );
                    let store = adyen_metadata.store.clone();
                    let device_fingerprint = adyen_metadata.device_fingerprint.clone();
                    let platform_chargeback_logic =
                        adyen_metadata.platform_chargeback_logic.clone();
                    let country_code = get_country_code(
                        item.router_data.resource_common_data.get_optional_billing(),
                    );

                    let payment_method =
                        PaymentMethod::AdyenMandatePaymentMethod(Box::new(AdyenMandate {
                            payment_type: PaymentType::Scheme,
                            stored_payment_method_id: token,
                            holder_name: None,
                        }));

                    Ok(Self {
                        amount,
                        merchant_account: auth_type.merchant_account,
                        payment_method,
                        reference: item
                            .router_data
                            .resource_common_data
                            .connector_request_reference_id
                            .clone(),
                        return_url,
                        shopper_interaction,
                        recurring_processing_model,
                        browser_info: get_browser_info(&item.router_data)?,
                        additional_data,
                        mpi_data: None,
                        telephone_number: item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_phone_number(),
                        shopper_name: get_shopper_name(
                            item.router_data.resource_common_data.get_optional_billing(),
                        ),
                        shopper_email: item
                            .router_data
                            .resource_common_data
                            .get_optional_billing_email(),
                        shopper_locale: item.router_data.request.locale.clone(),
                        social_security_number: None,
                        billing_address,
                        delivery_address: get_address_info(
                            item.router_data
                                .resource_common_data
                                .get_optional_shipping(),
                        )
                        .and_then(Result::ok),
                        country_code,
                        line_items: None,
                        shopper_reference,
                        store_payment_method,
                        channel: None,
                        shopper_statement: get_shopper_statement(&item.router_data),
                        shopper_ip: item.router_data.request.get_ip_address_as_optional(),
                        merchant_order_reference: item
                            .router_data
                            .request
                            .merchant_order_id
                            .clone(),
                        store,
                        splits: None,
                        device_fingerprint,
                        metadata: item
                            .router_data
                            .request
                            .metadata
                            .clone()
                            .map(|value| Secret::new(filter_adyen_metadata(value.expose()))),
                        platform_chargeback_logic,
                        session_validity: None,
                        application_info: get_application_info(
                            item.router_data
                                .request
                                .partner_merchant_identifier_details
                                .as_ref(),
                        ),
                    })
                }
                PaymentMethodData::Crypto(_)
                | PaymentMethodData::MandatePayment
                | PaymentMethodData::Reward
                | PaymentMethodData::RealTimePayment(_)
                | PaymentMethodData::Upi(_)
                | PaymentMethodData::OpenBanking(_)
                | PaymentMethodData::CardDetailsForNetworkTransactionId(_)
                | PaymentMethodData::DecryptedWalletTokenDetailsForNetworkTransactionId(_)
                | PaymentMethodData::CardWithNoCvc(_)
                | PaymentMethodData::MobilePayment(_) => Err(IntegrationError::NotImplemented(
                    ("payment method").into(),
                    Default::default(),
                )
                .into()),
            },
        }?;
        request.prepare_checkout_v72_addresses(billing_state_code, delivery_state_code)?;
        request.validate_checkout_v72_fields()?;
        Ok(request)
    }
}

impl<F, T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize>
    TryFrom<ResponseRouterData<AdyenPaymentResponse, AdyenRouterData<Self, T>>>
    for RouterDataV2<F, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>
where
    F: Clone,
{
    type Error = error_stack::Report<ConnectorError>;
    fn try_from(
        value: ResponseRouterData<AdyenPaymentResponse, AdyenRouterData<Self, T>>,
    ) -> Result<Self, Self::Error> {
        let capture_method = value.router_data.router_data.request.capture_method;
        let payment_method_type = value.router_data.router_data.request.payment_method_type;
        let request_incremental_authorization = value
            .router_data
            .router_data
            .request
            .request_incremental_authorization;
        Self::foreign_try_from((
            value,
            capture_method,
            false, // is_multiple_capture_psync_flow = false for authorize
            payment_method_type,
            request_incremental_authorization,
        ))
    }
}

fn get_shopper_statement<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
) -> Option<String> {
    item.request
        .billing_descriptor
        .clone()
        .and_then(|descriptor| descriptor.statement_descriptor)
}

fn get_recurring_processing_model<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
) -> Result<RecurringDetails, Error> {
    let shopper_reference = item.resource_common_data.get_connector_customer_id().ok();

    match (item.request.setup_future_usage, item.request.off_session) {
        // Setup for future off-session usage
        (Some(common_enums::FutureUsage::OffSession), _) => {
            let store_payment_method = item.request.is_mandate_payment();
            let shopper_reference =
                shopper_reference.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_customer_id",
                    context: Default::default(),
                })?;
            Ok((
                Some(AdyenRecurringModel::UnscheduledCardOnFile),
                Some(store_payment_method),
                Some(shopper_reference),
            ))
        }
        // Off-session payment
        (_, Some(true)) => {
            let shopper_reference =
                shopper_reference.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "connector_customer_id",
                    context: Default::default(),
                })?;
            Ok((
                Some(AdyenRecurringModel::UnscheduledCardOnFile),
                None,
                Some(shopper_reference),
            ))
        }
        // On-session payment
        _ => Ok((None, None, shopper_reference)),
    }
}

fn get_additional_data<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
) -> Result<Option<AdditionalData>, Error> {
    let (authorisation_type, manual_capture) = match item.request.capture_method {
        Some(common_enums::CaptureMethod::Manual)
        | Some(common_enums::CaptureMethod::ManualMultiple) => {
            (Some(AuthType::PreAuth), Some("true".to_string()))
        }
        _ => (None, None),
    };
    let riskdata = item
        .request
        .metadata
        .clone()
        .expose_option()
        .and_then(get_risk_data);

    let execute_three_d = if matches!(
        item.resource_common_data.auth_type,
        common_enums::AuthenticationType::ThreeDs
    ) {
        Some("true".to_string())
    } else {
        Some("false".to_string())
    };

    let capture_delay_hours =
        get_capture_delay_hours(&item.request.metadata, item.request.capture_method)?;

    let paymentdatasource = get_google_pay_payment_data_source(&item.request.payment_method_data);

    Ok(Some(AdditionalData {
        authorisation_type,
        manual_capture,
        execute_three_d,
        capture_delay_hours,
        network_tx_reference: None,
        recurring_detail_reference: None,
        recurring_shopper_reference: None,
        recurring_processing_model: None,
        paymentdatasource,
        riskdata,
        sca_exemption: item.request.authentication_data.as_ref().and_then(|data| {
            data.exemption_indicator
                .as_ref()
                .and_then(to_adyen_exemption)
        }),
        ..AdditionalData::default()
    }))
}

fn get_line_items<
    T: PaymentMethodDataTypes + std::fmt::Debug + Sync + Send + 'static + Serialize,
>(
    item: &AdyenRouterData<
        RouterDataV2<Authorize, PaymentFlowData, PaymentsAuthorizeData<T>, PaymentsResponseData>,
        T,
    >,
) -> Vec<LineItem> {
    let order_details = item.router_data.resource_common_data.order_details.clone();
    match order_details {
        Some(od) => od
            .iter()
            .enumerate()
            .map(|(i, data)| LineItem {
                amount_including_tax: Some(data.amount),
                amount_excluding_tax: Some(data.amount),
                description: Some(data.product_name.clone()),
                id: Some(format!("Items #{i}")),
                tax_amount: None,
                quantity: Some(data.quantity),
            })
            .collect(),
        None => {
            let line_item = LineItem {
                amount_including_tax: Some(item.router_data.request.money.amount()),
                amount_excluding_tax: Some(item.router_data.request.money.amount()),
                description: item.router_data.resource_common_data.description.clone(),
                id: Some(String::from("Items #1")),
                tax_amount: None,
                quantity: Some(1),
            };
            vec![line_item]
        }
    }
}
