//! Account Funding Transaction (AFT) tests: a proto request goes in, and the exact form body and
//! headers Stripe would receive come out.

use std::{collections::BTreeMap, marker::PhantomData, str::FromStr};

use common_utils::metadata::MaskedMetadata;
use domain_types::{
    connector_flow::{Authorize, PSync, RepeatPayment},
    connector_types::{
        PaymentFlowData, PaymentsAuthorizeData, PaymentsResponseData, PaymentsSyncData,
        RepeatPaymentData,
    },
    errors::IntegrationError,
    payment_method_data::DefaultPCIHolder,
    router_data::{ConnectorSpecificConfig, ErrorResponse},
    router_data_v2::RouterDataV2,
    router_response_types::Response,
    types::{
        build_request_data_with_required_pmd, build_request_data_with_some_pmd,
        AuthorizationRequest, Connectors,
    },
    utils::ForeignTryFrom,
};
use error_stack::Report;
use grpc_api_types::payments::{
    self as grpc, mandate_reference::MandateIdType, payment_method::PaymentMethod as Method,
    recipient_account::AccountType, recipient_bank_account::BankAccountType,
    sender_details::SenderType, token_payment_method_type::TokenPaymentMethod,
};
use hyperswitch_masking::{Maskable, PeekInterface, Secret};
use interfaces::connector_integration_v2::ConnectorIntegrationV2;
use serde_json::json;

use super::{transformers::PaymentIntentRequest, Stripe};

const SENDER: &str = "payment_details[money_services][account_funding][sender_details]";
const BENEFICIARY: &str = "payment_details[money_services][beneficiary_details]";
const TRANSACTION_TYPE: &str = "payment_details[money_services][transaction_type]";
const CATEGORY: &str =
    "payment_method_options[card][payment_details][money_services][account_funding][digital_asset_category]";
const TOKENIZATION_METHOD: &str = "payment_method_data[card][network_token][tokenization_method]";

const DEFAULT_VERSION: &str = "2022-11-15";
const AFT_VERSION: &str = "2026-06-24.preview";

type TestResult<T> = Result<T, Report<IntegrationError>>;
type Body = BTreeMap<String, String>;

/// What Stripe would receive: the decoded form body, and the value of every `stripe-version` header.
#[derive(Debug, PartialEq)]
struct Sent {
    body: Body,
    versions: Vec<String>,
}

fn secret(value: &str) -> Secret<String> {
    Secret::new(value.to_string())
}

fn some_secret(value: &str) -> Option<Secret<String>> {
    Some(secret(value))
}

fn card_number(value: &str) -> Option<cards::CardNumber> {
    Some(cards::CardNumber::from_str(value).expect("valid test card number"))
}

fn payment_method(method: Method) -> grpc::PaymentMethod {
    grpc::PaymentMethod {
        payment_method: Some(method),
    }
}

fn card() -> grpc::PaymentMethod {
    payment_method(Method::Card(grpc::CardDetails {
        card_number: card_number("4000000000000150"),
        card_exp_month: some_secret("12"),
        card_exp_year: some_secret("2030"),
        card_cvc: some_secret("123"),
        ..Default::default()
    }))
}

fn apple_pay() -> grpc::PaymentMethod {
    payment_method(Method::ApplePaySdk(grpc::AppleWallet {
        payment_data: Some(grpc::apple_wallet::PaymentData {
            payment_data: Some(
                grpc::apple_wallet::payment_data::PaymentData::DecryptedData(
                    grpc::ApplePayDecryptedData {
                        application_primary_account_number: card_number("4242424242424242"),
                        application_expiration_month: some_secret("12"),
                        application_expiration_year: some_secret("2030"),
                        payment_data: Some(grpc::ApplePayCryptogramData {
                            online_payment_cryptogram: some_secret("cryptogram"),
                            eci_indicator: Some("5".to_string()),
                        }),
                        ..Default::default()
                    },
                ),
            ),
        }),
        payment_method: Some(grpc::apple_wallet::PaymentMethod {
            display_name: "Visa 4242".to_string(),
            network: "Visa".to_string(),
            r#type: "debit".to_string(),
        }),
        transaction_identifier: "transaction".to_string(),
    }))
}

/// Decrypted Google Pay. `authenticated` is `assurance_details.card_holder_authenticated`.
fn google_pay(authenticated: Option<bool>, cryptogram: Option<&str>) -> grpc::PaymentMethod {
    payment_method(Method::GooglePaySdk(grpc::GoogleWallet {
        r#type: "CARD".to_string(),
        description: "Visa 4242".to_string(),
        info: Some(grpc::google_wallet::PaymentMethodInfo {
            card_network: "VISA".to_string(),
            card_details: "4242".to_string(),
            assurance_details: authenticated.map(|card_holder_authenticated| {
                grpc::google_wallet::payment_method_info::AssuranceDetails {
                    card_holder_authenticated,
                    account_verified: true,
                }
            }),
        }),
        tokenization_data: Some(grpc::google_wallet::TokenizationData {
            tokenization_data: Some(
                grpc::google_wallet::tokenization_data::TokenizationData::DecryptedData(
                    grpc::GooglePayDecryptedData {
                        card_exp_month: some_secret("12"),
                        card_exp_year: some_secret("2030"),
                        application_primary_account_number: card_number("4242424242424242"),
                        cryptogram: cryptogram.map(secret),
                        eci_indicator: None,
                    },
                ),
            ),
        }),
    }))
}

fn token(value: &str, wallet: Option<TokenPaymentMethod>) -> grpc::PaymentMethod {
    payment_method(Method::Token(grpc::TokenPaymentMethodType {
        token: some_secret(value),
        token_payment_method_type: wallet.map(Into::into),
    }))
}

/// The AFT part of a request, shared by Authorize and Charge.
#[derive(Clone)]
struct Aft {
    flag: Option<bool>,
    sender: Option<SenderType>,
    recipient: Option<grpc::RecipientDetails>,
    category: Option<grpc::DigitalAssetCategory>,
    customer: Option<grpc::Customer>,
}

impl Aft {
    /// Every AFT field, with the flag set and no crypto category (a fiat deposit).
    fn deposit() -> Self {
        Self {
            flag: Some(true),
            sender: Some(SenderType::Individual(sender())),
            recipient: Some(recipient()),
            category: None,
            customer: None,
        }
    }

    fn with_sender(sender: grpc::IndividualSenderDetails) -> Self {
        Self {
            sender: Some(SenderType::Individual(sender)),
            ..Self::deposit()
        }
    }

    fn with_recipient(recipient: grpc::RecipientDetails) -> Self {
        Self {
            recipient: Some(recipient),
            ..Self::deposit()
        }
    }

    fn with_account(account: AccountType) -> Self {
        Self::with_recipient(grpc::RecipientDetails {
            account: Some(grpc::RecipientAccount {
                account_type: Some(account),
            }),
            ..recipient()
        })
    }

    fn sender_details(&self) -> Option<grpc::SenderDetails> {
        self.sender.clone().map(|sender| grpc::SenderDetails {
            sender_type: Some(sender),
        })
    }

    fn connector_details(&self) -> Option<grpc::AdditionalConnectorDetails> {
        self.category
            .map(|category| grpc::AdditionalConnectorDetails {
                digital_asset_category: Some(category.into()),
                ..Default::default()
            })
    }
}

fn sender() -> grpc::IndividualSenderDetails {
    grpc::IndividualSenderDetails {
        first_name: some_secret("Jane"),
        last_name: some_secret("Doe"),
        date_of_birth: some_secret("1990-06-15"),
        address: Some(grpc::SenderAddress {
            line1: some_secret("10 Rue de Rivoli"),
            line2: some_secret("Apt 2"),
            line3: some_secret("never sent"),
            city: some_secret("Paris"),
            state: some_secret("IDF"),
            zip_code: some_secret("75001"),
            country_alpha2_code: Some(grpc::CountryAlpha2::Fr.into()),
        }),
        email: some_secret("jane@example.com"),
        phone_number: some_secret("7700900456"),
        phone_country_code: Some("+44".to_string()),
    }
}

fn recipient_address() -> grpc::Address {
    grpc::Address {
        first_name: some_secret("Janet"),
        last_name: some_secret("Roe"),
        line1: some_secret("1 Main St"),
        line2: some_secret("Floor 3"),
        line3: some_secret("never sent"),
        city: some_secret("Dublin"),
        state: some_secret("Leinster"),
        zip_code: some_secret("D01"),
        country_alpha2_code: Some(grpc::CountryAlpha2::Ie.into()),
        ..Default::default()
    }
}

fn recipient() -> grpc::RecipientDetails {
    grpc::RecipientDetails {
        account: Some(grpc::RecipientAccount {
            account_type: Some(AccountType::WalletId(secret("ACCT123"))),
        }),
        phone_number: some_secret("+447700900123"),
        tax_id: None,
        address: Some(recipient_address()),
        email: some_secret("janet@example.com"),
        date_of_birth: some_secret("1985-12-01"),
    }
}

fn money() -> Option<grpc::Money> {
    Some(grpc::Money {
        minor_amount: 10000,
        currency: grpc::Currency::Eur.into(),
    })
}

fn address() -> grpc::PaymentAddress {
    grpc::PaymentAddress {
        billing_address: Some(grpc::Address {
            first_name: some_secret("Jane"),
            last_name: some_secret("Doe"),
            line1: some_secret("10 Rue de Rivoli"),
            city: some_secret("Paris"),
            zip_code: some_secret("75001"),
            country_alpha2_code: Some(grpc::CountryAlpha2::Fr.into()),
            email: some_secret("jane@example.com"),
            ..Default::default()
        }),
        shipping_address: None,
    }
}

fn router_data<F, Req>(
    resource_common_data: PaymentFlowData,
    request: Req,
) -> RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData> {
    RouterDataV2 {
        flow: PhantomData,
        resource_common_data,
        connector_config: ConnectorSpecificConfig::Stripe {
            api_key: secret("sk_test_dummy"),
            base_url: None,
        },
        request,
        response: Err(ErrorResponse::default()),
    }
}

fn decode(raw_body: &str) -> Body {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(raw_body).expect("the body is form encoded");
    let body: Body = pairs.iter().cloned().collect();
    assert_eq!(body.len(), pairs.len(), "a key is sent twice: {raw_body}");
    body
}

/// Runs the connector and decodes what it would send.
fn send<F, Req>(
    data: &RouterDataV2<F, PaymentFlowData, Req, PaymentsResponseData>,
) -> TestResult<Sent>
where
    Stripe<DefaultPCIHolder>: ConnectorIntegrationV2<F, PaymentFlowData, Req, PaymentsResponseData>,
{
    let connector = Stripe::<DefaultPCIHolder>::new();
    let raw_body = connector
        .get_request_body(data)?
        .map(|request| request.content.get_inner_value().peek().clone())
        .unwrap_or_default();
    let versions = connector
        .get_headers(data)?
        .into_iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("stripe-version"))
        .map(|(_, value)| match value {
            Maskable::Masked(value) => value.peek().clone(),
            Maskable::Normal(value) => value,
        })
        .collect();
    Ok(Sent {
        body: decode(&raw_body),
        versions,
    })
}

fn authorize_data(
    method: grpc::PaymentMethod,
    aft: &Aft,
) -> TestResult<
    RouterDataV2<
        Authorize,
        PaymentFlowData,
        PaymentsAuthorizeData<DefaultPCIHolder>,
        PaymentsResponseData,
    >,
> {
    let request = AuthorizationRequest::from(grpc::PaymentServiceAuthorizeRequest {
        amount: money(),
        payment_method: Some(method.clone()),
        address: Some(address()),
        auth_type: grpc::AuthenticationType::NoThreeDs.into(),
        capture_method: Some(grpc::CaptureMethod::Automatic.into()),
        return_url: Some("https://example.com/return".to_string()),
        customer: aft.customer.clone(),
        is_account_funding_transaction: aft.flag,
        sender_details: aft.sender_details(),
        recipient_details: aft.recipient.clone(),
        additional_connector_details: aft.connector_details(),
        ..Default::default()
    });
    let common = PaymentFlowData::foreign_try_from((
        request.clone(),
        Connectors::default(),
        &MaskedMetadata::default(),
    ))?;
    let request: PaymentsAuthorizeData<DefaultPCIHolder> =
        build_request_data_with_required_pmd(Some(method), request)?;
    Ok(router_data(common, request))
}

fn authorize(method: grpc::PaymentMethod, aft: &Aft) -> TestResult<Sent> {
    send(&authorize_data(method, aft)?)
}

/// A merchant-initiated charge of a stored mandate.
fn charge(
    mandate: MandateIdType,
    method: Option<grpc::PaymentMethod>,
    method_type: Option<grpc::PaymentMethodType>,
    aft: &Aft,
) -> TestResult<Sent> {
    let request = grpc::RecurringPaymentServiceChargeRequest {
        connector_recurring_payment_id: Some(grpc::MandateReference {
            mandate_id_type: Some(mandate),
        }),
        amount: money(),
        payment_method: method.clone(),
        payment_method_type: method_type.map(Into::into),
        capture_method: Some(grpc::CaptureMethod::Automatic.into()),
        return_url: Some("https://example.com/return".to_string()),
        off_session: Some(true),
        customer: aft.customer.clone(),
        is_account_funding_transaction: aft.flag,
        sender_details: aft.sender_details(),
        recipient_details: aft.recipient.clone(),
        additional_connector_details: aft.connector_details(),
        ..Default::default()
    };
    let common = PaymentFlowData::foreign_try_from((
        request.clone(),
        Connectors::default(),
        &MaskedMetadata::default(),
    ))?;
    let request: RepeatPaymentData<DefaultPCIHolder> =
        build_request_data_with_some_pmd(method, request)?;
    send(&router_data::<RepeatPayment, _>(common, request))
}

fn saved_payment_method() -> MandateIdType {
    MandateIdType::ConnectorMandateId(grpc::ConnectorMandateReferenceId {
        connector_mandate_id: Some("pm_123".to_string()),
        ..Default::default()
    })
}

fn network_transaction_id() -> (MandateIdType, Option<grpc::PaymentMethod>) {
    (
        MandateIdType::NetworkMandateId(grpc::NetworkMandateId {
            network_transaction_id: "ntid_123".to_string(),
            transaction_link_id: None,
        }),
        Some(payment_method(Method::CardDetailsForNetworkTransactionId(
            grpc::CardDetailsForNetworkTransactionId {
                card_number: card_number("4000000000000150"),
                card_exp_month: some_secret("12"),
                card_exp_year: some_secret("2030"),
                ..Default::default()
            },
        ))),
    )
}

fn sync_data(
    flag: Option<bool>,
) -> TestResult<RouterDataV2<PSync, PaymentFlowData, PaymentsSyncData, PaymentsResponseData>> {
    let request = grpc::PaymentServiceGetRequest {
        connector_transaction_id: "pi_123".to_string(),
        amount: money(),
        is_account_funding_transaction: flag,
        ..Default::default()
    };
    let common = PaymentFlowData::foreign_try_from((
        request.clone(),
        Connectors::default(),
        &MaskedMetadata::default(),
    ))?;
    let request = PaymentsSyncData::foreign_try_from(request)?;
    Ok(router_data(common, request))
}

fn body<const N: usize>(fields: [(&str, &str); N]) -> Body {
    fields
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn merge(bodies: impl IntoIterator<Item = Body>) -> Body {
    bodies.into_iter().flatten().collect()
}

/// Fields every Authorize and Charge request carries.
fn common_body() -> Body {
    body([
        ("amount", "10000"),
        ("currency", "EUR"),
        ("metadata[order_id]", ""),
        ("return_url", "https://example.com/return"),
        ("confirm", "true"),
        ("capture_method", "automatic"),
        ("expand[0]", "latest_charge"),
    ])
}

fn authorize_body() -> Body {
    merge([
        common_body(),
        body([
            (
                "payment_method_data[billing_details][email]",
                "jane@example.com",
            ),
            (
                "payment_method_data[billing_details][address][country]",
                "FR",
            ),
            ("payment_method_data[billing_details][name]", "Jane Doe"),
            (
                "payment_method_data[billing_details][address][city]",
                "Paris",
            ),
            (
                "payment_method_data[billing_details][address][line1]",
                "10 Rue de Rivoli",
            ),
            (
                "payment_method_data[billing_details][address][postal_code]",
                "75001",
            ),
            ("payment_method_data[type]", "card"),
        ]),
    ])
}

fn raw_card_body(number: &str) -> Body {
    merge([
        authorize_body(),
        body([
            ("payment_method_data[card][number]", number),
            ("payment_method_data[card][exp_month]", "12"),
            ("payment_method_data[card][exp_year]", "2030"),
            (
                "payment_method_options[card][request_three_d_secure]",
                "automatic",
            ),
            ("payment_method_types[0]", "card"),
        ]),
    ])
}

fn card_body() -> Body {
    merge([
        raw_card_body("4000000000000150"),
        body([("payment_method_data[card][cvc]", "123")]),
    ])
}

fn network_token_body(tokenization_method: &str) -> Body {
    merge([
        authorize_body(),
        body([
            ("payment_method_data[card][exp_month]", "12"),
            ("payment_method_data[card][exp_year]", "2030"),
            ("payment_method_data[card][last4]", "4242"),
            (
                "payment_method_data[card][network_token][number]",
                "4242424242424242",
            ),
            ("payment_method_data[card][network_token][exp_month]", "12"),
            ("payment_method_data[card][network_token][exp_year]", "2030"),
            (TOKENIZATION_METHOD, tokenization_method),
            (
                "payment_method_options[card][network_token][cryptogram]",
                "cryptogram",
            ),
            ("payment_method_types[0]", "card"),
        ]),
    ])
}

fn apple_pay_body() -> Body {
    merge([
        network_token_body("apple_pay"),
        body([(
            "payment_method_options[card][network_token][electronic_commerce_indicator]",
            "05",
        )]),
    ])
}

fn saved_payment_method_body() -> Body {
    merge([
        common_body(),
        body([
            ("payment_method", "pm_123"),
            ("off_session", "true"),
            ("payment_method_types[0]", "card"),
        ]),
    ])
}

/// Every AFT field of [`Aft::deposit`], written out in full so that a typo in a key shows here.
fn aft_body() -> Body {
    body([
        ("payment_details[money_services][transaction_type]", "account_funding"),
        ("payment_details[money_services][account_funding][sender_details][given_name]", "Jane"),
        ("payment_details[money_services][account_funding][sender_details][surname]", "Doe"),
        ("payment_details[money_services][account_funding][sender_details][email]", "jane@example.com"),
        ("payment_details[money_services][account_funding][sender_details][phone]", "+447700900456"),
        ("payment_details[money_services][account_funding][sender_details][address][line1]", "10 Rue de Rivoli"),
        ("payment_details[money_services][account_funding][sender_details][address][line2]", "Apt 2"),
        ("payment_details[money_services][account_funding][sender_details][address][city]", "Paris"),
        ("payment_details[money_services][account_funding][sender_details][address][state]", "IDF"),
        ("payment_details[money_services][account_funding][sender_details][address][postal_code]", "75001"),
        ("payment_details[money_services][account_funding][sender_details][address][country]", "FR"),
        ("payment_details[money_services][account_funding][sender_details][date_of_birth][day]", "15"),
        ("payment_details[money_services][account_funding][sender_details][date_of_birth][month]", "6"),
        ("payment_details[money_services][account_funding][sender_details][date_of_birth][year]", "1990"),
        ("payment_details[money_services][beneficiary_details][given_name]", "Janet"),
        ("payment_details[money_services][beneficiary_details][surname]", "Roe"),
        ("payment_details[money_services][beneficiary_details][email]", "janet@example.com"),
        ("payment_details[money_services][beneficiary_details][phone]", "+447700900123"),
        ("payment_details[money_services][beneficiary_details][address][line1]", "1 Main St"),
        ("payment_details[money_services][beneficiary_details][address][line2]", "Floor 3"),
        ("payment_details[money_services][beneficiary_details][address][city]", "Dublin"),
        ("payment_details[money_services][beneficiary_details][address][state]", "Leinster"),
        ("payment_details[money_services][beneficiary_details][address][postal_code]", "D01"),
        ("payment_details[money_services][beneficiary_details][address][country]", "IE"),
        ("payment_details[money_services][beneficiary_details][date_of_birth][day]", "1"),
        ("payment_details[money_services][beneficiary_details][date_of_birth][month]", "12"),
        ("payment_details[money_services][beneficiary_details][date_of_birth][year]", "1985"),
        ("payment_details[money_services][beneficiary_details][account_reference]", "ACCT123"),
    ])
}

fn sent(body: Body, version: &str) -> Sent {
    Sent {
        body,
        versions: vec![version.to_string()],
    }
}

/// An AFT request: the ordinary body plus every AFT field, on the AFT API version.
fn sent_as_aft(ordinary_body: Body) -> Sent {
    sent(merge([ordinary_body, aft_body()]), AFT_VERSION)
}

fn aft_value(sent: &Sent, party: &str, field: &str) -> Option<String> {
    sent.body.get(&format!("{party}{field}")).cloned()
}

fn missing_field(result: TestResult<Sent>) -> &'static str {
    match result.expect_err("a field is missing").current_context() {
        IntegrationError::MissingRequiredField { field_name, .. } => field_name,
        other => panic!("expected a missing field error, got {other:?}"),
    }
}

fn not_supported(result: TestResult<Sent>) -> String {
    let error = result.expect_err("not supported");
    match error.current_context() {
        IntegrationError::NotSupported { .. } => error.current_context().to_string(),
        other => panic!("expected a not supported error, got {other:?}"),
    }
}

/// The field name and the suggested action of an invalid data format error.
fn invalid_data_format(result: TestResult<Sent>) -> (&'static str, Option<String>) {
    match result.expect_err("invalid data").current_context() {
        IntegrationError::InvalidDataFormat {
            field_name,
            context,
        } => (field_name, context.suggested_action.clone()),
        other => panic!("expected an invalid data format error, got {other:?}"),
    }
}

#[test]
fn card_aft_sends_every_field() {
    assert_eq!(
        authorize(card(), &Aft::deposit()).expect("card AFT"),
        sent_as_aft(card_body())
    );
}

#[test]
fn wallet_aft_sends_the_decrypted_token_and_every_field() {
    for (name, method, body) in [
        ("apple pay", apple_pay(), apple_pay_body()),
        (
            "google pay, cardholder authenticated",
            google_pay(Some(true), Some("cryptogram")),
            network_token_body("google_pay_dpan"),
        ),
        (
            "google pay, no assurance details",
            google_pay(None, Some("cryptogram")),
            network_token_body("google_pay_dpan"),
        ),
        (
            "google pay, cardholder not authenticated",
            google_pay(Some(false), Some("cryptogram")),
            network_token_body("google_pay_ecommerce_token"),
        ),
        (
            "google pay, no cryptogram",
            google_pay(Some(false), None),
            raw_card_body("4242424242424242"),
        ),
    ] {
        assert_eq!(
            authorize(method, &Aft::deposit()).expect(name),
            sent_as_aft(body),
            "{name}"
        );
    }
}

/// A wallet exchanged for a Stripe token is still an AFT, and is pinned to cards too.
#[test]
fn tokenized_wallet_aft_is_pinned_to_cards() {
    for wallet in [TokenPaymentMethod::ApplePay, TokenPaymentMethod::GooglePay] {
        assert_eq!(
            authorize(token("tok_123", Some(wallet)), &Aft::deposit()).expect("tokenized AFT"),
            sent_as_aft(merge([
                authorize_body(),
                body([
                    ("payment_method_data[card][token]", "tok_123"),
                    ("payment_method_types[0]", "card"),
                ]),
            ])),
            "{wallet:?}"
        );
    }
}

#[test]
fn saved_payment_method_aft_sends_every_field() {
    for method_type in [
        None,
        Some(grpc::PaymentMethodType::Credit),
        Some(grpc::PaymentMethodType::Debit),
        Some(grpc::PaymentMethodType::ApplePay),
        Some(grpc::PaymentMethodType::GooglePay),
    ] {
        assert_eq!(
            charge(saved_payment_method(), None, method_type, &Aft::deposit())
                .expect("saved payment method AFT"),
            sent_as_aft(saved_payment_method_body()),
            "{method_type:?}"
        );
    }
}

#[test]
fn network_transaction_id_aft_sends_every_field() {
    let (mandate, method) = network_transaction_id();
    assert_eq!(
        charge(mandate, method, None, &Aft::deposit()).expect("network transaction ID AFT"),
        sent_as_aft(merge([
            common_body(),
            body([
                ("payment_method_data[type]", "card"),
                ("payment_method_data[card][number]", "4000000000000150"),
                ("payment_method_data[card][exp_month]", "12"),
                ("payment_method_data[card][exp_year]", "2030"),
                (
                    "payment_method_options[card][mit_exemption][network_transaction_id]",
                    "ntid_123",
                ),
                ("off_session", "true"),
                ("payment_method_types[0]", "card"),
            ]),
        ]))
    );
}

#[test]
fn instant_buy_adds_the_crypto_category() {
    use grpc::DigitalAssetCategory as Category;
    for (category, value) in [
        (Category::Stablecoin, "stablecoin"),
        (Category::BlockchainNative, "blockchain_native"),
        (Category::Nft, "nft"),
        (Category::OtherNonFiat, "other_non_fiat"),
    ] {
        let aft = Aft {
            category: Some(category),
            ..Aft::deposit()
        };
        let with_category =
            |ordinary_body| sent_as_aft(merge([ordinary_body, body([(CATEGORY, value)])]));
        assert_eq!(
            authorize(card(), &aft).expect("instant buy"),
            with_category(card_body())
        );
        assert_eq!(
            charge(saved_payment_method(), None, None, &aft).expect("saved card instant buy"),
            with_category(saved_payment_method_body())
        );
    }
}

/// Full sender, recipient and category data without the flag is an ordinary payment. The expected
/// bodies were captured from the connector before it knew about AFTs.
#[test]
fn without_the_flag_nothing_changes() {
    for flag in [None, Some(false)] {
        let aft = Aft {
            flag,
            category: Some(grpc::DigitalAssetCategory::BlockchainNative),
            ..Aft::deposit()
        };
        for (name, method, body) in [
            ("card", card(), card_body()),
            ("apple pay", apple_pay(), apple_pay_body()),
            (
                "google pay, cardholder not authenticated",
                google_pay(Some(false), Some("cryptogram")),
                network_token_body("google_pay_dpan"),
            ),
            (
                "apple pay token",
                token("tok_123", Some(TokenPaymentMethod::ApplePay)),
                merge([
                    authorize_body(),
                    body([("payment_method_data[card][token]", "tok_123")]),
                ]),
            ),
        ] {
            assert_eq!(
                authorize(method, &aft).expect(name),
                sent(body, DEFAULT_VERSION),
                "{name}"
            );
        }
        assert_eq!(
            charge(saved_payment_method(), None, None, &aft).expect("saved card"),
            sent(saved_payment_method_body(), DEFAULT_VERSION)
        );
    }
}

#[test]
fn sync_uses_the_aft_version_only_for_an_aft() {
    for (flag, version) in [
        (Some(true), AFT_VERSION),
        (Some(false), DEFAULT_VERSION),
        (None, DEFAULT_VERSION),
    ] {
        let data = sync_data(flag).expect("sync data");
        assert_eq!(send(&data).expect("sync").versions, [version], "{flag:?}");
    }
}

#[test]
fn both_parties_and_their_names_are_required() {
    let with_address = |address| {
        Aft::with_recipient(grpc::RecipientDetails {
            address,
            ..recipient()
        })
    };
    for (aft, field_name) in [
        (
            Aft {
                sender: None,
                ..Aft::deposit()
            },
            "sender_details",
        ),
        (
            Aft::with_sender(grpc::IndividualSenderDetails {
                first_name: None,
                ..sender()
            }),
            "sender_details.individual.first_name",
        ),
        (
            Aft::with_sender(grpc::IndividualSenderDetails {
                last_name: some_secret("  "),
                ..sender()
            }),
            "sender_details.individual.last_name",
        ),
        (
            Aft {
                recipient: None,
                ..Aft::deposit()
            },
            "recipient_details",
        ),
        (with_address(None), "recipient_details.address.first_name"),
        (
            with_address(Some(grpc::Address {
                first_name: some_secret(" "),
                ..recipient_address()
            })),
            "recipient_details.address.first_name",
        ),
        (
            with_address(Some(grpc::Address {
                last_name: None,
                ..recipient_address()
            })),
            "recipient_details.address.last_name",
        ),
    ] {
        assert_eq!(missing_field(authorize(card(), &aft)), field_name);
        assert_eq!(
            missing_field(charge(saved_payment_method(), None, None, &aft)),
            field_name
        );
    }
}

#[test]
fn only_the_names_are_required() {
    let aft = Aft {
        sender: Some(SenderType::Individual(grpc::IndividualSenderDetails {
            first_name: some_secret("Jane"),
            last_name: some_secret("Doe"),
            ..Default::default()
        })),
        recipient: Some(grpc::RecipientDetails {
            address: Some(grpc::Address {
                first_name: some_secret("Janet"),
                last_name: some_secret("Roe"),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Aft::deposit()
    };
    assert_eq!(
        authorize(card(), &aft).expect("minimal AFT"),
        sent(minimal_aft_card_body(), AFT_VERSION)
    );
}

fn minimal_aft_card_body() -> Body {
    merge([
        card_body(),
        body([
            (TRANSACTION_TYPE, "account_funding"),
            (&format!("{SENDER}[given_name]"), "Jane"),
            (&format!("{SENDER}[surname]"), "Doe"),
            (&format!("{BENEFICIARY}[given_name]"), "Janet"),
            (&format!("{BENEFICIARY}[surname]"), "Roe"),
        ]),
    ])
}

/// Stripe answers 400 to an empty string, so blank values are left out like missing ones.
#[test]
fn blank_values_are_never_sent() {
    for blank in ["", "   "] {
        let aft = Aft {
            sender: Some(SenderType::Individual(grpc::IndividualSenderDetails {
                date_of_birth: None,
                address: Some(grpc::SenderAddress {
                    line1: some_secret(blank),
                    line2: some_secret(blank),
                    line3: some_secret(blank),
                    city: some_secret(blank),
                    state: some_secret(blank),
                    zip_code: some_secret(blank),
                    country_alpha2_code: None,
                }),
                email: None,
                phone_number: some_secret(blank),
                ..sender()
            })),
            recipient: Some(grpc::RecipientDetails {
                account: Some(grpc::RecipientAccount {
                    account_type: Some(AccountType::WalletId(secret(blank))),
                }),
                phone_number: some_secret(blank),
                tax_id: None,
                address: Some(grpc::Address {
                    first_name: some_secret("Janet"),
                    last_name: some_secret("Roe"),
                    line1: some_secret(blank),
                    line2: some_secret(blank),
                    line3: some_secret(blank),
                    city: some_secret(blank),
                    state: some_secret(blank),
                    zip_code: some_secret(blank),
                    ..Default::default()
                }),
                email: None,
                date_of_birth: None,
            }),
            ..Aft::deposit()
        };
        assert_eq!(
            authorize(card(), &aft).expect("AFT with blank values"),
            sent(minimal_aft_card_body(), AFT_VERSION),
            "{blank:?}"
        );
    }
}

#[test]
fn sender_phone_gets_one_plus_and_the_country_code() {
    for (country_code, number, expected) in [
        (Some("+44"), "7700900456", "+447700900456"),
        (Some("44"), "7700900456", "+447700900456"),
        (Some("+44"), "+447700900456", "+447700900456"),
        (None, "+447700900456", "+447700900456"),
        (None, "7700900456", "7700900456"),
        (Some(""), "7700900456", "7700900456"),
    ] {
        let aft = Aft::with_sender(grpc::IndividualSenderDetails {
            phone_country_code: country_code.map(str::to_string),
            phone_number: some_secret(number),
            ..sender()
        });
        assert_eq!(
            aft_value(&authorize(card(), &aft).expect("AFT"), SENDER, "[phone]").as_deref(),
            Some(expected),
            "{country_code:?} {number}"
        );
    }
}

#[test]
fn sender_date_of_birth_falls_back_to_the_customer() {
    let customer = Some(grpc::Customer {
        date_of_birth: some_secret("1970-01-31"),
        ..Default::default()
    });
    let without_date = || grpc::IndividualSenderDetails {
        date_of_birth: None,
        ..sender()
    };
    for (aft, expected) in [
        (
            Aft {
                customer: customer.clone(),
                ..Aft::deposit()
            },
            [Some("15"), Some("6"), Some("1990")],
        ),
        (
            Aft {
                customer,
                ..Aft::with_sender(without_date())
            },
            [Some("31"), Some("1"), Some("1970")],
        ),
        (Aft::with_sender(without_date()), [None, None, None]),
    ] {
        for sent in [
            authorize(card(), &aft),
            charge(saved_payment_method(), None, None, &aft),
        ] {
            let sent = sent.expect("AFT");
            let date = ["day", "month", "year"]
                .map(|part| aft_value(&sent, SENDER, &format!("[date_of_birth][{part}]")));
            assert_eq!(date.each_ref().map(Option::as_deref), expected);
        }
    }
}

#[test]
fn account_reference_takes_any_account_except_a_card_number() {
    let bank = |bank_account_type| {
        AccountType::BankAccount(grpc::RecipientBankAccount {
            bank_account_type: Some(bank_account_type),
        })
    };
    for (account, expected) in [
        (AccountType::WalletId(secret("wallet")), "wallet"),
        (
            AccountType::Email(secret("jane@example.com")),
            "jane@example.com",
        ),
        (
            AccountType::PhoneNumber(secret("+447700900456")),
            "+447700900456",
        ),
        (AccountType::SocialNetworkId(secret("jane.doe")), "jane.doe"),
        (
            bank(BankAccountType::Iban(grpc::RecipientBankAccountIban {
                iban: some_secret("GB29NWBK60161331926819"),
            })),
            "GB29NWBK60161331926819",
        ),
        (
            bank(BankAccountType::RoutingNumber(
                grpc::RecipientBankAccountRoutingNumber {
                    account_number: some_secret("000123456789"),
                    routing_number: some_secret("110000000"),
                },
            )),
            "000123456789",
        ),
        (
            bank(BankAccountType::Bic(grpc::RecipientBankAccountBic {
                account_number: some_secret("000123456789"),
                bic: some_secret("HBUKGB4B"),
            })),
            "000123456789",
        ),
        (
            bank(BankAccountType::AccountNumber(
                grpc::RecipientBareAccountNumber {
                    account_number: some_secret("000123456789"),
                },
            )),
            "000123456789",
        ),
        (
            bank(BankAccountType::TruncatedPan(
                grpc::RecipientBankAccountTruncatedPan {
                    card_isin: some_secret("424242"),
                    last4: some_secret("4242"),
                },
            )),
            "4242424242",
        ),
    ] {
        let sent = authorize(card(), &Aft::with_account(account)).expect("AFT");
        assert_eq!(
            aft_value(&sent, BENEFICIARY, "[account_reference]").as_deref(),
            Some(expected)
        );
    }

    let card_account = AccountType::CardNumber(
        cards::CardNumber::from_str("4242424242424242").expect("valid test card number"),
    );
    assert_eq!(
        not_supported(authorize(card(), &Aft::with_account(card_account))),
        "a card number as a recipient account identifier is not supported by stripe"
    );
}

#[test]
fn truncated_card_number_is_only_the_first_six_and_last_four_digits() {
    let truncated = |card_isin: &str, last4: &str| {
        let account = AccountType::BankAccount(grpc::RecipientBankAccount {
            bank_account_type: Some(BankAccountType::TruncatedPan(
                grpc::RecipientBankAccountTruncatedPan {
                    card_isin: some_secret(card_isin),
                    last4: some_secret(last4),
                },
            )),
        });
        authorize(card(), &Aft::with_account(account))
    };

    let sent = truncated("400000", "0150").expect("AFT");
    assert_eq!(
        aft_value(&sent, BENEFICIARY, "[account_reference]").as_deref(),
        Some("4000000150")
    );

    const CARD_ISIN: &str = "recipient_details.account.card_isin";
    const LAST4: &str = "recipient_details.account.last4";
    let suggested_action =
        "Send only the first 6 digits of the card number in card_isin and its last 4 digits in last4.";
    for (card_isin, last4, field_name) in [
        // Joined, these would be a full 16-digit card number.
        ("424242424242", "4242", CARD_ISIN),
        ("42424", "4242", CARD_ISIN),
        ("4242424", "4242", CARD_ISIN),
        ("42424a", "4242", CARD_ISIN),
        // Not trimmed.
        (" 424242", "4242", CARD_ISIN),
        ("", "4242", CARD_ISIN),
        ("424242", "424", LAST4),
        ("424242", "42424", LAST4),
        // The card_isin is checked first.
        ("42424", "424", CARD_ISIN),
    ] {
        assert_eq!(
            invalid_data_format(truncated(card_isin, last4)),
            (field_name, Some(suggested_action.to_string())),
            "{card_isin:?} {last4:?}"
        );
    }
}

#[test]
fn account_funding_data_debug_shows_no_personal_values() {
    let account_funding = PaymentIntentRequest::try_from(super::StripeRouterData {
        connector: (*Stripe::<DefaultPCIHolder>::new()).clone(),
        router_data: authorize_data(card(), &Aft::deposit()).expect("router data"),
    })
    .expect("AFT")
    .account_funding
    .expect("AFT fields");
    let debug = format!("{account_funding:?}");

    for value in [
        "Jane",
        "Doe",
        "Janet",
        "Roe",
        "jane@example.com",
        "janet@example.com",
        "+447700900456",
        "+447700900123",
        "1990",
        "1985",
        "10 Rue de Rivoli",
        "1 Main St",
        "ACCT123",
    ] {
        assert!(
            !debug.contains(value),
            "{value} appears in the Debug output"
        );
    }
}

#[test]
fn company_sender_is_not_supported() {
    let aft = Aft {
        sender: Some(SenderType::Corporate(grpc::CorporateSenderDetails {
            company_name: some_secret("Example Trading Ltd"),
            ..Default::default()
        })),
        ..Aft::deposit()
    };
    for result in [
        authorize(card(), &aft),
        charge(saved_payment_method(), None, None, &aft),
    ] {
        assert_eq!(
            not_supported(result),
            "a company as the sender of an account funding transaction is not supported by stripe"
        );
    }
}

#[test]
fn other_payment_methods_are_not_supported() {
    const MESSAGE: &str =
        "this payment method for an account funding transaction is not supported by stripe";
    let ordinary = Aft {
        flag: None,
        ..Aft::deposit()
    };
    for method in [
        payment_method(Method::Klarna(grpc::Klarna {})),
        payment_method(Method::Ideal(grpc::Ideal::default())),
        payment_method(Method::AmazonPayRedirect(grpc::AmazonPayRedirectWallet {})),
        token("pm_123", Some(TokenPaymentMethod::Klarna)),
    ] {
        assert!(
            authorize(method.clone(), &ordinary).is_ok(),
            "works without the flag: {method:?}"
        );
        assert_eq!(not_supported(authorize(method, &Aft::deposit())), MESSAGE);
    }
    for method_type in [
        grpc::PaymentMethodType::KlarnaBnpl,
        grpc::PaymentMethodType::Sepa,
    ] {
        assert!(charge(saved_payment_method(), None, Some(method_type), &ordinary).is_ok());
        assert_eq!(
            not_supported(charge(
                saved_payment_method(),
                None,
                Some(method_type),
                &Aft::deposit()
            )),
            MESSAGE
        );
    }
}

fn response(status_code: u16, body: serde_json::Value) -> Response {
    Response {
        headers: None,
        response: body.to_string().into_bytes().into(),
        status_code,
    }
}

/// A PaymentIntent as the AFT API version returns it, from the Stripe sandbox.
fn payment_intent(fields: serde_json::Value) -> serde_json::Value {
    let party = json!({
        "address": {"city": "Paris", "country": "FR", "line1": "10 Rue de Rivoli", "postal_code": "75001"},
        "date_of_birth": {"day": 15, "month": 6, "year": 1990},
        "email": "jane@example.com", "given_name": "Jane", "phone": "+447700900456", "surname": "Doe"
    });
    let mut intent = json!({
        "id": "pi_123", "object": "payment_intent", "agent_details": null,
        "allowed_payment_method_types": null, "amount": 10000, "amount_capturable": 0,
        "amount_details": {"surcharge": {}, "tip": {}}, "automatic_payment_methods": null,
        "capture_method": "automatic", "confirmation_method": "automatic", "created": 1797523229,
        "currency": "eur", "customer": null, "customer_account": null, "last_payment_error": null,
        "livemode": false, "managed_payments": {"enabled": false}, "metadata": {},
        "payment_details": {
            "customer_reference": null,
            "money_services": {
                "account_funding": {"sender_details": party},
                "beneficiary_details": party,
                "transaction_type": "account_funding"
            },
            "order_reference": null
        },
        "payment_method": "pm_123",
        "payment_method_options": {"card": {
            "installments": null, "mandate_options": null, "network": null,
            "request_three_d_secure": "automatic"
        }},
        "payment_method_types": ["card"], "payment_record": null, "setup_future_usage": null
    });
    if let (Some(intent), serde_json::Value::Object(fields)) = (intent.as_object_mut(), fields) {
        intent.extend(fields);
    }
    intent
}

#[test]
fn aft_responses_are_understood() {
    let succeeded = payment_intent(json!({
        "status": "succeeded", "amount_received": 10000, "next_action": null,
        "latest_charge": {
            "id": "ch_123", "object": "charge", "amount": 10000, "amount_captured": 10000,
            "payment_method_details": {"type": "card", "card": {
                "account_funding": {"status": "enabled"}, "amount_authorized": 10000,
                "brand": "visa", "country": "US",
                "checks": {"address_line1_check": null, "address_postal_code_check": null, "cvc_check": "pass"},
                "exp_month": 12, "exp_year": 2030, "extended_authorization": {"status": "disabled"},
                "last4": "0150", "network": "visa", "network_transaction_id": "821228711611010",
                "overcapture": {"maximum_amount_capturable": 10000, "status": "unavailable"},
                "three_d_secure": null, "wallet": null
            }}
        }
    }));
    let requires_action = payment_intent(json!({
        "status": "requires_action", "amount_received": 0, "latest_charge": null,
        "next_action": {"type": "redirect_to_url", "redirect_to_url": {
            "return_url": "https://example.com/return",
            "url": "https://hooks.stripe.com/3d_secure_2/hosted"
        }}
    }));
    let connector = Stripe::<DefaultPCIHolder>::new();
    for (intent, status) in [
        (succeeded, common_enums::AttemptStatus::Charged),
        (
            requires_action,
            common_enums::AttemptStatus::AuthenticationPending,
        ),
    ] {
        let authorized = connector
            .handle_response_v2(
                &authorize_data(card(), &Aft::deposit()).expect("authorize data"),
                None,
                response(200, intent.clone()),
            )
            .expect("the authorize response parses");
        assert_eq!(authorized.resource_common_data.status, status);

        let synced = connector
            .handle_response_v2(
                &sync_data(Some(true)).expect("sync data"),
                None,
                response(200, intent),
            )
            .expect("the sync response parses");
        assert_eq!(synced.resource_common_data.status, status);
    }
}

/// Extended authorization, overcapture and incremental authorization are Stripe's to refuse; the
/// caller must get its explanation.
#[test]
fn stripe_refusal_reaches_the_caller() {
    let message = "You cannot use extended authorization with account funding transactions.";
    let data = authorize_data(card(), &Aft::deposit()).expect("authorize data");
    let error = ConnectorIntegrationV2::<Authorize, _, PaymentsAuthorizeData<DefaultPCIHolder>, _>::get_error_response_v2(
        Stripe::<DefaultPCIHolder>::new(),
        response(
            400,
            json!({"error": {
                "code": "payment_intent_invalid_parameter", "message": message,
                "type": "invalid_request_error"
            }}),
        ),
        None,
        &data.connector_config,
    )
    .expect("the error parses");
    assert_eq!(error.code, "payment_intent_invalid_parameter");
    assert_eq!(error.message, message);
}
