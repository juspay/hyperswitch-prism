use crate::types::ResponseRouterData;
use common_utils::{
    errors::CustomResult,
    types::{AmountConvertor, StringMajorUnit, StringMajorUnitForConnector},
};
use domain_types::payment_method_data::PaymentMethodDataTypes;
use domain_types::{
    connector_flow::{PayoutCreate, PayoutGet, PayoutTransfer, ServerAuthenticationToken},
    connector_types::{
        ServerAuthenticationTokenRequestData, ServerAuthenticationTokenResponseData,
    },
    errors::{ConnectorError, IntegrationError, IntegrationErrorContext},
    merchant_authentication_flow_data::MerchantAuthenticationFlowData,
    payouts::{
        payout_method_data::{
            Bank, PayoutMethodData, PixBankTransfer, PixEmvBankTransfer, PixKeyBankTransfer,
            TedBankTransfer,
        },
        payouts_types::{
            PayoutCreateRequest, PayoutCreateResponse, PayoutFlowData, PayoutGetRequest,
            PayoutGetResponse, PayoutTransferRequest, PayoutTransferResponse,
        },
    },
    router_data::ConnectorSpecificConfig,
    router_data_v2::RouterDataV2,
};
use error_stack::ResultExt;
use hyperswitch_masking::{ExposeInterface, PeekInterface, Secret};
use serde::{Deserialize, Serialize};

pub(super) const SANTANDER_PIX_DOCS_URL: &str =
    "https://developer.santander.com.br/api/user-guide/transfers-pix";

pub(super) const SANTANDER_TED_DOCS_URL: &str =
    "https://developer.santander.com.br/api/user-guide/ted-transfers";

pub(super) fn santander_doc_url_from_method_type(
    pmt: Option<common_enums::PaymentMethodType>,
) -> CustomResult<&'static str, IntegrationError> {
    match pmt {
        Some(common_enums::PaymentMethodType::Ted) => Ok(SANTANDER_TED_DOCS_URL),
        Some(common_enums::PaymentMethodType::Pix) => Ok(SANTANDER_PIX_DOCS_URL),
        other => Err(IntegrationError::NotSupported {
            message: "unsupported payout method type for Santander".to_string(),
            connector: "santander",
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "payout_method_type {other:?} is not supported; expected Pix or Ted"
                )),
                suggested_action: Some(
                    "Use a PIX or TED bank transfer as the payout method".to_string(),
                ),
                doc_url: None,
            },
        }
        .into()),
    }
}

pub(super) fn santander_doc_url<
    T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize,
>(
    payout_method_data: &Option<PayoutMethodData<T>>,
) -> CustomResult<&'static str, IntegrationError> {
    match payout_method_data {
        Some(PayoutMethodData::Bank(Bank::Ted(_))) => Ok(SANTANDER_TED_DOCS_URL),
        Some(PayoutMethodData::Bank(Bank::Pix(_)))
        | Some(PayoutMethodData::Bank(Bank::PixKey(_)))
        | Some(PayoutMethodData::Bank(Bank::PixEmv(_))) => Ok(SANTANDER_PIX_DOCS_URL),
        other => Err(IntegrationError::NotSupported {
            message: "unsupported payout method type for Santander".to_string(),
            connector: "santander",
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "payout_method_data {other:?} is not supported; expected Pix, PixKey, PixEmv, or Ted"
                )),
                suggested_action: Some(
                    "Use a PIX or TED bank transfer as the payout method".to_string(),
                ),
                doc_url: None,
            },
        }
        .into()),
    }
}

// ===== AUTH TYPE =====

pub struct SantanderAuthType {
    pub client_id: Secret<String>,
    pub client_secret: Secret<String>,
    pub workspace_id: String,
    pub certificates: Option<Secret<String>>,
    pub private_key: Option<Secret<String>>,
}

impl TryFrom<&ConnectorSpecificConfig> for SantanderAuthType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(config: &ConnectorSpecificConfig) -> Result<Self, Self::Error> {
        match config {
            ConnectorSpecificConfig::Santander {
                client_id,
                client_secret,
                workspace_id,
                certificates,
                private_key,
                ..
            } => Ok(Self {
                client_id: client_id.clone(),
                client_secret: client_secret.clone(),
                workspace_id: workspace_id.clone(),
                certificates: certificates.clone(),
                private_key: private_key.clone(),
            }),
            _ => Err(IntegrationError::FailedToObtainAuthType {
                context: IntegrationErrorContext {
                    additional_context: Some("invalid or missing auth credentials".to_string()),
                    suggested_action: Some("verify connector auth configuration".to_string()),
                    doc_url: None,
                },
            }
            .into()),
        }
    }
}

// ===== ERROR RESPONSE =====

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SantanderErrorResponse {
    #[serde(alias = "_errorCode")]
    pub code: String,
    #[serde(alias = "_message")]
    pub message: String,
    #[serde(alias = "_details")]
    pub details: Option<String>,
    #[serde(alias = "_timestamp")]
    pub timestamp: Option<String>,
    #[serde(alias = "_traceId")]
    pub trace_id: Option<String>,
    #[serde(default, alias = "_errors")]
    pub errors: Vec<SantanderErrorDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SantanderErrorDetail {
    #[serde(alias = "_code")]
    pub code: Option<String>,
    #[serde(alias = "_field")]
    pub field: Option<String>,
    #[serde(alias = "_message")]
    pub message: Option<String>,
}

// ===== ACCESS TOKEN REQUEST/RESPONSE =====

#[derive(Debug, Serialize)]
pub struct SantanderAccessTokenRequest {
    pub grant_type: String,
    pub client_id: Secret<String>,
    pub client_secret: Secret<String>,
}

impl
    TryFrom<
        &RouterDataV2<
            ServerAuthenticationToken,
            MerchantAuthenticationFlowData,
            ServerAuthenticationTokenRequestData,
            ServerAuthenticationTokenResponseData,
        >,
    > for SantanderAccessTokenRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        req: &RouterDataV2<
            ServerAuthenticationToken,
            MerchantAuthenticationFlowData,
            ServerAuthenticationTokenRequestData,
            ServerAuthenticationTokenResponseData,
        >,
    ) -> Result<Self, Self::Error> {
        let auth = SantanderAuthType::try_from(&req.connector_config)?;
        Ok(Self {
            grant_type: req.request.grant_type.clone(),
            client_id: auth.client_id,
            client_secret: auth.client_secret,
        })
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SantanderAccessTokenResponse {
    pub access_token: String,
    pub token_type: Option<String>,
    pub expires_in: Option<i64>,
}

// ===== PIX KEY TYPE DETECTION =====

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SantanderDictCodeType {
    Email,
    Cpf,
    Cnpj,
    Cellular,
    Evp,
}

pub fn detect_dict_code_type(key: &str) -> SantanderDictCodeType {
    let key = key.trim();

    let all_cpf_cnpj_chars = key.chars().all(|character| {
        character.is_ascii_digit() || character == '.' || character == '-' || character == '/'
    });

    let mut dict_code_type = SantanderDictCodeType::Evp;

    if key.contains('@') {
        dict_code_type = SantanderDictCodeType::Email;
    } else if key.starts_with('+') {
        dict_code_type = SantanderDictCodeType::Cellular;
    } else if all_cpf_cnpj_chars {
        dict_code_type = if cpf_cnpj::cpf::validate(key) {
            SantanderDictCodeType::Cpf
        } else if cpf_cnpj::cnpj::validate(key) {
            SantanderDictCodeType::Cnpj
        } else {
            SantanderDictCodeType::Evp
        };
    }

    dict_code_type
}
fn parse_digits_i64(
    value: &str,
    field_name: &'static str,
    doc_url: &'static str,
) -> Result<i64, error_stack::Report<IntegrationError>> {
    let digits: String = value.chars().filter(|ch| ch.is_ascii_digit()).collect();

    if digits.is_empty() {
        return Err(IntegrationError::MissingRequiredField {
            field_name,
            context: IntegrationErrorContext {
                additional_context: Some(format!("Field '{field_name}' contained no digits")),
                suggested_action: Some(format!(
                    "Provide a non-empty numeric value for '{field_name}'"
                )),
                doc_url: Some(doc_url.to_string()),
            },
        }
        .into());
    }

    digits
        .parse::<i64>()
        .change_context(IntegrationError::InvalidDataFormat {
            field_name,
            context: IntegrationErrorContext {
                additional_context: Some(format!(
                    "Field '{field_name}' could not be parsed as an integer"
                )),
                suggested_action: Some(format!(
                    "Ensure '{field_name}' contains only numeric characters"
                )),
                doc_url: Some(doc_url.to_string()),
            },
        })
}

// ===== PAYOUT CREATE REQUEST =====

#[derive(Debug, Serialize)]
pub enum SantanderAccountType {
    #[serde(rename = "CONTA_CORRENTE")]
    ContaCorrente,
    #[serde(rename = "CONTA_POUPANCA")]
    ContaPoupanca,
    #[serde(rename = "CONTA_SALARIO")]
    ContaSalario,
    #[serde(rename = "CONTA_PAGAMENTO")]
    ContaPagamento,
}

impl TryFrom<common_enums::BankType> for SantanderAccountType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(bank_type: common_enums::BankType) -> Result<Self, Self::Error> {
        match bank_type {
            common_enums::BankType::Checking => Ok(Self::ContaCorrente),
            common_enums::BankType::Savings => Ok(Self::ContaPoupanca),
            common_enums::BankType::Salary => Ok(Self::ContaSalario),
            common_enums::BankType::Payment => Ok(Self::ContaPagamento),
            _ => Err(error_stack::report!(IntegrationError::NotSupported {
                message: "unsupported bank account type".to_string(),
                connector: "santander",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "bank_account_type {bank_type:?} is not supported by Santander"
                    )),
                    suggested_action: Some(
                        "Use one of: Checking, Savings, Salary, or Payment bank account types"
                            .to_string(),
                    ),
                    doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                },
            })),
        }
    }
}

#[derive(Debug, Serialize)]
pub enum SantanderTedAccountType {
    #[serde(rename = "CC")]
    Checking,
    #[serde(rename = "PP")]
    Savings,
    #[serde(rename = "PG")]
    Payment,
}

impl TryFrom<common_enums::BankType> for SantanderTedAccountType {
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(bank_type: common_enums::BankType) -> Result<Self, Self::Error> {
        match bank_type {
            common_enums::BankType::Checking => Ok(Self::Checking),
            common_enums::BankType::Savings => Ok(Self::Savings),
            common_enums::BankType::Payment => Ok(Self::Payment),
            _ => Err(error_stack::report!(IntegrationError::NotSupported {
                message: "unsupported bank account type for TED transfer".to_string(),
                connector: "santander",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "bank_account_type {bank_type:?} is not supported by Santander TED"
                    )),
                    suggested_action: Some(
                        "Use one of: Checking, Savings, or Payment bank account types for TED transfers"
                            .to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            })),
        }
    }
}

#[derive(Debug, Serialize)]
pub enum SantanderDocumentType {
    CPF,
    CNPJ,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderBeneficiary {
    pub branch: String,
    pub number: Secret<String>,
    #[serde(rename = "type")]
    pub account_type: SantanderAccountType,
    pub document_type: SantanderDocumentType,
    pub document_number: Secret<String>,
    pub name: Secret<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ispb: Option<Secret<String>>,
}

fn pix_bank_identifiers(
    bank_code: Option<String>,
    ispb: Option<Secret<String>>,
) -> CustomResult<(Option<String>, Option<Secret<String>>), IntegrationError> {
    let ispb = ispb
        .map(|value| {
            value
                .expose()
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|value| !value.is_empty())
        .map(Secret::new);
    match (ispb, bank_code.filter(|value| !value.trim().is_empty())) {
        (Some(ispb), _) => Ok((None, Some(ispb))),
        (None, Some(bank_code)) => Ok((Some(bank_code), None)),
        (None, None) => Err(IntegrationError::MissingRequiredField {
            field_name: "payout_method_data.ispb or payout_method_data.bank_code",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "Pix bank transfers require either ISPB or bank code".to_string(),
                ),
                suggested_action: Some(
                    "Provide ispb or the COMPE bank_code in payout_method_data".to_string(),
                ),
                doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
            },
        }
        .into()),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderPixPayoutCreateRequest {
    pub payment_value: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dict_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dict_code_type: Option<SantanderDictCodeType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qr_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remittance_information: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payment_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ibge_town_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beneficiary: Option<SantanderBeneficiary>,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, PayoutCreateResponse>,
    > for SantanderPixPayoutCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        req: &RouterDataV2<
            PayoutCreate,
            PayoutFlowData,
            PayoutCreateRequest<T>,
            PayoutCreateResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let converter = StringMajorUnitForConnector;
        let payment_value = converter.convert(&req.request.money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to convert payout amount to string major unit".to_string(),
                    ),
                    suggested_action: Some(
                        "Verify the payout amount and currency are valid".to_string(),
                    ),
                    doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                },
            },
        )?;

        let (dict_code, dict_code_type, qr_code, beneficiary) = match req
            .request
            .payout_method_data
            .clone()
        {
            Some(PayoutMethodData::Bank(Bank::PixKey(PixKeyBankTransfer { pix_key }))) => {
                let key_str = pix_key.clone().expose();
                let code_type = detect_dict_code_type(&key_str);
                let normalized_key = match code_type {
                    SantanderDictCodeType::Cpf | SantanderDictCodeType::Cnpj => Secret::new(
                        key_str
                            .chars()
                            .filter(|c| c.is_ascii_digit())
                            .collect::<String>(),
                    ),
                    _ => pix_key,
                };
                (Some(normalized_key), Some(code_type), None, None)
            }
            Some(PayoutMethodData::Bank(Bank::PixEmv(PixEmvBankTransfer { emv }))) => {
                (None, None, Some(emv), None)
            }
            Some(PayoutMethodData::Bank(Bank::Pix(PixBankTransfer {
                bank_branch,
                bank_account_number,
                tax_id,
                ispb,
                bank_code,
                bank_account_type,
                account_holder_name,
                ..
            }))) => {
                let bank_branch = bank_branch
                    .as_deref()
                    .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "payout_method_data.bank_branch",
                    context: IntegrationErrorContext {
                        additional_context: Some("missing required field: bank_branch".to_string()),
                        suggested_action: Some(
                            "Provide the bank branch in payout_method_data for Pix bank transfers"
                                .to_string(),
                        ),
                        doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                    },
                })?;
                let branch = bank_branch.to_string();

                let number = bank_account_number.clone();

                let tax_id_secret =
                    tax_id
                        .as_ref()
                        .ok_or(IntegrationError::MissingRequiredField {
                            field_name: "payout_method_data.tax_id",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "missing required field: tax_id".to_string(),
                                ),
                                suggested_action: Some(
                                    "Provide a valid CPF or CNPJ tax_id in payout_method_data"
                                        .to_string(),
                                ),
                                doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                            },
                        })?;

                let document_type = if cpf_cnpj::cpf::validate(tax_id_secret.peek()) {
                    SantanderDocumentType::CPF
                } else if cpf_cnpj::cnpj::validate(tax_id_secret.peek()) {
                    SantanderDocumentType::CNPJ
                } else {
                    return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                        field_name: "payout_method_data.tax_id",
                        context: IntegrationErrorContext {
                            additional_context: Some(
                                "tax_id failed CPF and CNPJ validation".to_string(),
                            ),
                            suggested_action: Some(
                                "Provide a valid 11-digit CPF or 14-digit CNPJ as tax_id"
                                    .to_string(),
                            ),
                            doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                        },
                    }));
                };

                let document_number = Secret::new(
                    tax_id_secret
                        .peek()
                        .chars()
                        .filter(|ch| ch.is_ascii_digit())
                        .collect::<String>(),
                );

                let (bank_code, ispb_str) = pix_bank_identifiers(bank_code, ispb)?;

                let name = account_holder_name.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "payout_method_data.account_holder_name",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "missing required field: account_holder_name".to_string(),
                        ),
                        suggested_action: Some(
                            "Provide the beneficiary account holder name in payout_method_data"
                                .to_string(),
                        ),
                        doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                    },
                })?;

                let beneficiary = SantanderBeneficiary {
                    branch,
                    number,
                    account_type: {
                        let bank_type = bank_account_type.ok_or(
                            IntegrationError::MissingRequiredField {
                                field_name: "payout_method_data.bank_account_type",
                                context: IntegrationErrorContext {
                                    additional_context: Some(
                                        "missing required field: bank_account_type".to_string(),
                                    ),
                                    suggested_action: Some(
                                        "Provide a valid bank_account_type (Checking, Savings, Salary, or Payment)".to_string(),
                                    ),
                                    doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                                },
                            },
                        )?;
                        SantanderAccountType::try_from(bank_type)?
                    },
                    document_type,
                    document_number,
                    name,
                    bank_code,
                    ispb: ispb_str,
                };

                (None, None, None, Some(beneficiary))
            }
            _ => return Err(IntegrationError::NotSupported {
                message: "payout method not supported".to_string(),
                connector: "santander",
                context: IntegrationErrorContext {
                    additional_context: Some("unsupported payout method type".to_string()),
                    suggested_action: Some(
                        "Use Pix (bank transfer, pix key, or pix EMV) or Ted as the payout method"
                            .to_string(),
                    ),
                    doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                },
            }
            .into()),
        };

        Ok(Self {
            payment_value,
            dict_code,
            dict_code_type,
            qr_code,
            remittance_information: None,
            payment_date: None,
            ibge_town_code: None,
            tags: None,
            beneficiary,
        })
    }
}

// ===== PAYOUT CREATE REQUEST ENVELOPE =====

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SantanderPayoutCreateRequest {
    Pix(Box<SantanderPixPayoutCreateRequest>),
    Ted(Box<SantanderTedPayoutCreateRequest>),
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, PayoutCreateResponse>,
    > for SantanderPayoutCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        req: &RouterDataV2<
            PayoutCreate,
            PayoutFlowData,
            PayoutCreateRequest<T>,
            PayoutCreateResponse,
        >,
    ) -> Result<Self, Self::Error> {
        match &req.request.payout_method_data {
            Some(PayoutMethodData::Bank(Bank::Ted(_))) => {
                SantanderTedPayoutCreateRequest::try_from(req).map(|r| Self::Ted(Box::new(r)))
            }
            Some(PayoutMethodData::Bank(Bank::Pix(_)))
            | Some(PayoutMethodData::Bank(Bank::PixKey(_)))
            | Some(PayoutMethodData::Bank(Bank::PixEmv(_))) => {
                SantanderPixPayoutCreateRequest::try_from(req).map(|r| Self::Pix(Box::new(r)))
            }
            other => Err(IntegrationError::NotSupported {
                message: "unsupported payout method type for Santander".to_string(),
                connector: "santander",
                context: IntegrationErrorContext {
                    additional_context: Some(format!(
                        "payout_method_data {other:?} is not supported; expected Pix, PixKey, PixEmv, or Ted"
                    )),
                    suggested_action: Some(
                        "Use a PIX or TED bank transfer as the payout method".to_string(),
                    ),
                    doc_url: Some(SANTANDER_PIX_DOCS_URL.to_string()),
                },
            }
            .into()),
        }
    }
}

// ===== TED CREATE REQUEST =====

#[derive(Debug, Serialize)]
pub enum SantanderTedPurpose {
    #[serde(rename = "OTHERS-99999")]
    Others,
}

#[derive(Debug, Serialize)]
pub enum SantanderTedDestinationType {
    #[serde(rename = "STR0008")]
    Str0008,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderTedPayoutDestinationAccount {
    pub bank_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ispb_code: Option<Secret<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_code: Option<String>,
    pub account_number: Secret<String>,
    #[serde(rename = "typeAccount")]
    pub account_type: SantanderTedAccountType,
    pub legal_entity_identifier: SantanderDocumentType,
    pub document_identifier_number: Secret<String>,
    pub name: Secret<String>,
    pub purpose: SantanderTedPurpose,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderTedSourceAccount {
    pub branch_code: String,
    pub account_number: Secret<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderTedPayoutCreateRequest {
    pub transfer_value: StringMajorUnit,
    pub source_account: SantanderTedSourceAccount,
    pub destination_type: SantanderTedDestinationType,
    pub destination_account: SantanderTedPayoutDestinationAccount,
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, PayoutCreateResponse>,
    > for SantanderTedPayoutCreateRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        req: &RouterDataV2<
            PayoutCreate,
            PayoutFlowData,
            PayoutCreateRequest<T>,
            PayoutCreateResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let converter = StringMajorUnitForConnector;
        let transfer_value = converter.convert(&req.request.money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to convert payout amount to string major unit".to_string(),
                    ),
                    suggested_action: Some(
                        "Verify the payout amount and currency are valid".to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            },
        )?;

        let source_account = match req.request.source_bank_data.clone() {
            Some(Bank::Ted(TedBankTransfer {
                bank_branch,
                bank_account_number,
                ..
            })) => {
                let branch_code = bank_branch.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "source_bank_data.bank_branch",
                    context: IntegrationErrorContext {
                        additional_context: Some("missing required field: bank_branch".to_string()),
                        suggested_action: Some(
                            "Provide the source bank branch in source_bank_data".to_string(),
                        ),
                        doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                    },
                })?;
                Some(SantanderTedSourceAccount {
                    branch_code,
                    account_number: bank_account_number,
                })
            }
            Some(Bank::Pix(PixBankTransfer {
                bank_branch: Some(branch_code),
                bank_account_number,
                ..
            })) => Some(SantanderTedSourceAccount {
                branch_code,
                account_number: bank_account_number,
            }),
            _ => None,
        }
        .ok_or(IntegrationError::MissingRequiredField {
            field_name: "source_bank_data",
            context: IntegrationErrorContext {
                additional_context: Some(
                    "TED requires a source account with a branch and account number".to_string(),
                ),
                suggested_action: Some(
                    "Provide TED or Pix source_bank_data with bank_branch and bank_account_number"
                        .to_string(),
                ),
                doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
            },
        })?;

        let ted = match &req.request.payout_method_data {
            Some(PayoutMethodData::Bank(Bank::Ted(ted))) => ted,
            _ => {
                return Err(IntegrationError::NotSupported {
                    message: "payout method not supported for TED".to_string(),
                    connector: "santander",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "Expected TED bank transfer payout method data".to_string(),
                        ),
                        suggested_action: Some(
                            "Use TED bank transfer as the payout method".to_string(),
                        ),
                        doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                    },
                }
                .into())
            }
        };

        let bank_code = ted
            .bank_code
            .clone()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "payout_method_data.bank_code",
                context: IntegrationErrorContext {
                    additional_context: Some("missing required field: bank_code".to_string()),
                    suggested_action: Some(
                        "Provide the COMPE bank code in payout_method_data for TED transfers"
                            .to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            })?;

        let tax_id = ted
            .tax_id
            .as_ref()
            .ok_or(IntegrationError::MissingRequiredField {
                field_name: "payout_method_data.tax_id",
                context: IntegrationErrorContext {
                    additional_context: Some("missing required field: tax_id".to_string()),
                    suggested_action: Some(
                        "Provide a valid CPF or CNPJ tax_id in payout_method_data".to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            })?;

        let legal_entity_identifier = if cpf_cnpj::cpf::validate(tax_id.peek()) {
            SantanderDocumentType::CPF
        } else if cpf_cnpj::cnpj::validate(tax_id.peek()) {
            SantanderDocumentType::CNPJ
        } else {
            return Err(error_stack::report!(IntegrationError::InvalidDataFormat {
                field_name: "payout_method_data.tax_id",
                context: IntegrationErrorContext {
                    additional_context: Some("tax_id failed CPF and CNPJ validation".to_string()),
                    suggested_action: Some(
                        "Provide a valid 11-digit CPF or 14-digit CNPJ as tax_id".to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            }));
        };

        let document_identifier_number = Secret::new(
            tax_id
                .peek()
                .chars()
                .filter(|ch| ch.is_ascii_digit())
                .collect::<String>(),
        );

        let name =
            ted.account_holder_name
                .clone()
                .ok_or(IntegrationError::MissingRequiredField {
                    field_name: "payout_method_data.account_holder_name",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "missing required field: account_holder_name".to_string(),
                        ),
                        suggested_action: Some(
                            "Provide the beneficiary account holder name in payout_method_data"
                                .to_string(),
                        ),
                        doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                    },
                })?;

        let account_type = ted
            .bank_account_type
            .ok_or_else(|| {
                error_stack::report!(IntegrationError::MissingRequiredField {
                    field_name: "payout_method_data.bank_account_type",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "missing required field: bank_account_type".to_string(),
                        ),
                        suggested_action: Some(
                            "Provide a valid bank_account_type (Checking, Savings, or Payment)"
                                .to_string(),
                        ),
                        doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                    },
                })
            })
            .and_then(SantanderTedAccountType::try_from)?;

        let ispb_code = ted.ispb.clone().map(|raw| {
            Secret::new(
                raw.expose()
                    .chars()
                    .filter(|ch| ch.is_ascii_digit())
                    .collect::<String>(),
            )
        });

        if matches!(account_type, SantanderTedAccountType::Payment) && ispb_code.is_none() {
            Err(error_stack::report!(IntegrationError::MissingRequiredField {
                field_name: "payout_method_data.ispb",
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "ispb is required when bank_account_type is Payment (PG)".to_string(),
                    ),
                    suggested_action: Some(
                        "Provide the 8-digit ISPB code in payout_method_data for Payment account TED transfers"
                            .to_string(),
                    ),
                    doc_url: Some(SANTANDER_TED_DOCS_URL.to_string()),
                },
            }))
        } else {
            Ok(Self {
                transfer_value,
                source_account,
                destination_type: SantanderTedDestinationType::Str0008,
                destination_account: SantanderTedPayoutDestinationAccount {
                    bank_code,
                    ispb_code,
                    branch_code: ted.bank_branch.clone(),
                    account_number: ted.bank_account_number.clone(),
                    account_type,
                    legal_entity_identifier,
                    document_identifier_number,
                    name,
                    purpose: SantanderTedPurpose::Others,
                },
            })
        }
    }
}

// ===== PAYOUT TRANSFER REQUEST =====

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderDebitAccount {
    pub branch: i64,
    pub number: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SantanderTransferStatus {
    Authorized,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderPixTransferRequest {
    pub payment_value: StringMajorUnit,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debit_account: Option<SantanderDebitAccount>,
    pub status: SantanderTransferStatus,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderTedTransferRequest {
    pub source_account: SantanderTedSourceAccount,
    pub status: SantanderTransferStatus,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SantanderTransferRequest {
    Pix(SantanderPixTransferRequest),
    Ted(SantanderTedTransferRequest),
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &RouterDataV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest<T>,
            PayoutTransferResponse,
        >,
    > for SantanderTransferRequest
{
    type Error = error_stack::Report<IntegrationError>;

    fn try_from(
        req: &RouterDataV2<
            PayoutTransfer,
            PayoutFlowData,
            PayoutTransferRequest<T>,
            PayoutTransferResponse,
        >,
    ) -> Result<Self, Self::Error> {
        let doc_url = santander_doc_url(&req.request.payout_method_data)?;
        if matches!(
            &req.request.payout_method_data,
            Some(PayoutMethodData::Bank(Bank::Ted(_)))
        ) {
            let source_account = match req.request.source_bank_data.clone() {
                Some(Bank::Ted(TedBankTransfer {
                    bank_branch,
                    bank_account_number,
                    ..
                }))
                | Some(Bank::Pix(PixBankTransfer {
                    bank_branch,
                    bank_account_number,
                    ..
                })) => {
                    let branch_code =
                        bank_branch.ok_or(IntegrationError::MissingRequiredField {
                            field_name: "source_bank_data.bank_branch",
                            context: IntegrationErrorContext {
                                additional_context: Some(
                                    "TED authorization requires a source branch".to_string(),
                                ),
                                suggested_action: Some(
                                    "Provide source_bank_data.bank_branch".to_string(),
                                ),
                                doc_url: Some(doc_url.to_string()),
                            },
                        })?;
                    SantanderTedSourceAccount {
                        branch_code,
                        account_number: bank_account_number,
                    }
                }
                _ => return Err(IntegrationError::MissingRequiredField {
                    field_name: "source_bank_data",
                    context: IntegrationErrorContext {
                        additional_context: Some(
                            "TED authorization requires a source account".to_string(),
                        ),
                        suggested_action: Some(
                            "Provide TED or Pix source_bank_data with a branch and account number"
                                .to_string(),
                        ),
                        doc_url: Some(doc_url.to_string()),
                    },
                }
                .into()),
            };
            return Ok(Self::Ted(SantanderTedTransferRequest {
                source_account,
                status: SantanderTransferStatus::Authorized,
            }));
        }
        let converter = StringMajorUnitForConnector;
        let payment_value = converter.convert(&req.request.money).change_context(
            IntegrationError::RequestEncodingFailed {
                context: IntegrationErrorContext {
                    additional_context: Some(
                        "Failed to convert payout amount to string major unit".to_string(),
                    ),
                    suggested_action: Some(
                        "Verify the payout amount and currency are valid".to_string(),
                    ),
                    doc_url: Some(doc_url.to_string()),
                },
            },
        )?;

        let debit_account = match req.request.source_bank_data.clone() {
            Some(Bank::Pix(PixBankTransfer {
                bank_branch,
                bank_account_number,
                ..
            })) => {
                let bank_branch = bank_branch.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "source_bank_data.bank_branch",
                    context: IntegrationErrorContext {
                        additional_context: Some("missing required field: bank_branch".to_string()),
                        suggested_action: Some(
                            "Provide the source bank branch in source_bank_data".to_string(),
                        ),
                        doc_url: Some(doc_url.to_string()),
                    },
                })?;
                let branch =
                    parse_digits_i64(&bank_branch, "source_bank_data.bank_branch", doc_url)?;
                let bank_account_number = bank_account_number.expose();
                let number = parse_digits_i64(
                    &bank_account_number,
                    "source_bank_data.bank_account_number",
                    doc_url,
                )?;
                Some(SantanderDebitAccount { branch, number })
            }
            Some(Bank::Ted(TedBankTransfer {
                bank_branch,
                bank_account_number,
                ..
            })) => {
                let bank_branch = bank_branch.ok_or(IntegrationError::MissingRequiredField {
                    field_name: "source_bank_data.bank_branch",
                    context: IntegrationErrorContext {
                        additional_context: Some("missing required field: bank_branch".to_string()),
                        suggested_action: Some(
                            "Provide the source bank branch in source_bank_data".to_string(),
                        ),
                        doc_url: Some(doc_url.to_string()),
                    },
                })?;
                let branch =
                    parse_digits_i64(&bank_branch, "source_bank_data.bank_branch", doc_url)?;
                let bank_account_number = bank_account_number.expose();
                let number = parse_digits_i64(
                    &bank_account_number,
                    "source_bank_data.bank_account_number",
                    doc_url,
                )?;
                Some(SantanderDebitAccount { branch, number })
            }
            Some(_) => {
                return Err(IntegrationError::NotSupported {
                    message: "source bank data type not supported".to_string(),
                    connector: "santander",
                    context: IntegrationErrorContext {
                        additional_context: Some("unsupported source bank data type".to_string()),
                        suggested_action: Some(
                            "Use Pix or TED bank transfer as the source bank data type".to_string(),
                        ),
                        doc_url: Some(doc_url.to_string()),
                    },
                }
                .into());
            }
            None => None,
        };

        Ok(Self::Pix(SantanderPixTransferRequest {
            payment_value,
            debit_account,
            status: SantanderTransferStatus::Authorized,
        }))
    }
}

// ===== PAYOUT RESPONSE =====

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SantanderPayoutResponse {
    pub id: String,
    pub status: SantanderPayoutStatus,
}

// ===== PAYOUT STATUS =====

#[derive(Debug, Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SantanderPayoutStatus {
    ReadyToPay,
    PendingConfirmation,
    Payed,
    Rejected,
    Refunded,
    #[serde(other)]
    Unknown,
}

impl SantanderPayoutStatus {
    pub fn get_payout_status(&self) -> common_enums::PayoutStatus {
        match self {
            Self::PendingConfirmation | Self::Unknown => common_enums::PayoutStatus::Pending,
            Self::ReadyToPay => common_enums::PayoutStatus::RequiresFulfillment,
            Self::Payed => common_enums::PayoutStatus::Success,
            Self::Rejected => common_enums::PayoutStatus::Failure,
            Self::Refunded => common_enums::PayoutStatus::Reversed,
        }
    }
}

// ===== PAYOUT GET / VOID RESPONSE =====

#[derive(Debug, Deserialize, Serialize)]
pub struct SantanderStatusResponse {
    pub id: String,
    pub status: SantanderPayoutStatus,
}

// ===== RESPONSE TRANSFORMER IMPLS =====

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &ResponseRouterData<
            SantanderPayoutResponse,
            RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, Self>,
        >,
    > for PayoutCreateResponse
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: &ResponseRouterData<
            SantanderPayoutResponse,
            RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, Self>,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
            payout_status: item.response.status.get_payout_status(),
            connector_payout_id: Some(item.response.id.clone()),
            status_code: item.http_code,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<
        &ResponseRouterData<
            SantanderPayoutResponse,
            RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, Self>,
        >,
    > for PayoutTransferResponse
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: &ResponseRouterData<
            SantanderPayoutResponse,
            RouterDataV2<PayoutTransfer, PayoutFlowData, PayoutTransferRequest<T>, Self>,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
            payout_status: item.response.status.get_payout_status(),
            connector_payout_id: Some(item.response.id.clone()),
            status_code: item.http_code,
        })
    }
}

impl
    TryFrom<
        &ResponseRouterData<
            SantanderStatusResponse,
            RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, Self>,
        >,
    > for PayoutGetResponse
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: &ResponseRouterData<
            SantanderStatusResponse,
            RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, Self>,
        >,
    ) -> Result<Self, Self::Error> {
        Ok(Self {
            merchant_payout_id: item.router_data.request.merchant_payout_id.clone(),
            payout_status: item.response.status.get_payout_status(),
            connector_payout_id: Some(item.response.id.clone()),
            status_code: item.http_code,
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<SantanderPayoutResponse, Self>>
    for RouterDataV2<PayoutCreate, PayoutFlowData, PayoutCreateRequest<T>, PayoutCreateResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SantanderPayoutResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_response = PayoutCreateResponse::try_from(&item)?;
        Ok(Self {
            resource_common_data: item.router_data.resource_common_data.clone(),
            response: Ok(payout_response),
            ..item.router_data.clone()
        })
    }
}

impl<T: PaymentMethodDataTypes + std::fmt::Debug + Send + Sync + 'static + Serialize>
    TryFrom<ResponseRouterData<SantanderPayoutResponse, Self>>
    for RouterDataV2<
        PayoutTransfer,
        PayoutFlowData,
        PayoutTransferRequest<T>,
        PayoutTransferResponse,
    >
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SantanderPayoutResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_response = PayoutTransferResponse::try_from(&item)?;
        Ok(Self {
            resource_common_data: item.router_data.resource_common_data.clone(),
            response: Ok(payout_response),
            ..item.router_data.clone()
        })
    }
}

impl TryFrom<ResponseRouterData<SantanderStatusResponse, Self>>
    for RouterDataV2<PayoutGet, PayoutFlowData, PayoutGetRequest, PayoutGetResponse>
{
    type Error = error_stack::Report<ConnectorError>;

    fn try_from(
        item: ResponseRouterData<SantanderStatusResponse, Self>,
    ) -> Result<Self, Self::Error> {
        let payout_response = PayoutGetResponse::try_from(&item)?;
        Ok(Self {
            resource_common_data: item.router_data.resource_common_data.clone(),
            response: Ok(payout_response),
            ..item.router_data.clone()
        })
    }
}
