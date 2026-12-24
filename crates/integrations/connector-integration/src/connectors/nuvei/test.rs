#![allow(clippy::expect_used)]

use common_enums::{AttemptStatus, AuthenticationType, CountryAlpha2, PaymentMethod};
use common_utils::pii::Email;
use domain_types::{
    connector_types::{
        AirlineData, AirlineJourneyDetails, AirlineLocation, AirlineSegment, DomainData,
        PaymentFlowData,
    },
    errors::IntegrationError,
    payment_address::{Address, AddressDetails, PaymentAddress, StateDetails},
    utils::ForeignTryFrom,
};
use hyperswitch_masking::{ExposeInterface, Secret};
use serde_json::{json, Value};

use super::transformers::{
    billing_names, get_nuvei_airline_addendums, get_required_billing_address,
    nuvei_airline_carrier_and_number,
};

fn legs(data: AirlineData) -> Value {
    let domain = DomainData {
        airline_data: Some(data),
        ..Default::default()
    };
    let addendums = get_nuvei_airline_addendums(Some(&domain))
        .expect("airline mapping succeeds")
        .expect("airline addendums exist");
    let value = serde_json::to_value(addendums.expose()).expect("addendums serialize");
    value
        .pointer("/airlines/reservationDetails/flightLegDetails")
        .expect("flight leg details exist")
        .clone()
}

fn segment(journey_no: Option<u32>, number: &str) -> AirlineSegment {
    AirlineSegment {
        journey_no,
        marketing_carrier_code: Some("AI".to_owned()),
        flight_number: Some(number.to_owned()),
        operating_carrier_code: Some("AI".to_owned()),
        operating_flight_number: Some(number.to_owned()),
        ..Default::default()
    }
}

#[test]
fn journeys_group_connections_and_preserve_return_flight() {
    let result = legs(AirlineData {
        flight_journeys: vec![
            AirlineJourneyDetails {
                journey_no: Some(1),
                ..Default::default()
            },
            AirlineJourneyDetails {
                journey_no: Some(2),
                ..Default::default()
            },
        ],
        flight_segments: vec![
            segment(Some(1), "101"),
            segment(Some(1), "102"),
            segment(Some(2), "201"),
        ],
        ..Default::default()
    });
    assert_eq!(result.as_array().expect("legs are an array").len(), 2);
    assert_eq!(
        result
            .pointer("/0/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "X"
    );
    assert_eq!(
        result
            .pointer("/0/flightNumber")
            .expect("expected flight leg field exists")
            .clone(),
        "AI 101"
    );
    assert_eq!(
        result
            .pointer("/1/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "O"
    );
    assert_eq!(
        result
            .pointer("/1/flightNumber")
            .expect("expected flight leg field exists")
            .clone(),
        "AI 201"
    );
}

#[test]
fn no_journeys_preserves_segments_and_explicit_stopover() {
    let mut explicit = segment(Some(2), "201");
    explicit.stopover_code = Some("X".to_owned());
    let result = legs(AirlineData {
        flight_segments: vec![segment(Some(1), "101"), segment(Some(1), "102"), explicit],
        ..Default::default()
    });
    assert_eq!(result.as_array().expect("legs are an array").len(), 3);
    assert_eq!(
        result
            .pointer("/0/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "X"
    );
    assert_eq!(
        result
            .pointer("/1/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "O"
    );
    assert_eq!(
        result
            .pointer("/2/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "X"
    );
}

#[test]
fn missing_journey_numbers_do_not_group_unrelated_segments() {
    let result = legs(AirlineData {
        flight_segments: vec![segment(None, "101"), segment(None, "201")],
        ..Default::default()
    });
    assert_eq!(
        result
            .pointer("/0/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "O"
    );
    assert_eq!(
        result
            .pointer("/1/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "O"
    );
}

#[test]
fn journey_without_segments_retains_endpoints_and_omits_missing_flight_fields() {
    let result = legs(AirlineData {
        flight_journeys: vec![AirlineJourneyDetails {
            journey_no: Some(1),
            departure: Some(AirlineLocation {
                airport_code: Some("DEL".to_owned()),
                ..Default::default()
            }),
            arrival: Some(AirlineLocation {
                airport_code: Some("BLR".to_owned()),
                ..Default::default()
            }),
            ..Default::default()
        }],
        ..Default::default()
    });
    assert_eq!(
        result
            .pointer("/0/departureAirport")
            .expect("expected flight leg field exists")
            .clone(),
        "DEL"
    );
    assert_eq!(
        result
            .pointer("/0/destinationAirport")
            .expect("expected flight leg field exists")
            .clone(),
        "BLR"
    );
    assert_eq!(
        result
            .pointer("/0/stopOverCode")
            .expect("expected flight leg field exists")
            .clone(),
        "O"
    );
    assert!(result
        .get(0)
        .expect("expected flight leg exists")
        .get("airlineCode")
        .is_none());
    assert!(result
        .get(0)
        .expect("expected flight leg exists")
        .get("flightNumber")
        .is_none());
}

#[test]
fn airline_dates_preserve_wall_clock_and_drop_fractional_seconds() {
    for input in [
        "2026-12-01T10:30:45",
        "2026-12-01T10:30:45.123",
        "2026-12-01T10:30:45 +05:30",
        "2026-12-01T10:30:45 -05:00",
    ] {
        let result = legs(AirlineData {
            flight_segments: vec![AirlineSegment {
                departure: Some(AirlineLocation {
                    date_time: Some(input.to_owned()),
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(
            result
                .pointer("/0/departureDate")
                .expect("expected flight leg field exists")
                .clone(),
            json!("2026-12-01 10:30:45")
        );
    }
}

#[test]
fn billing_names_fill_each_missing_field() {
    for (first, last, holder, expected) in [
        (
            Some("Jane"),
            Some("Smith"),
            Some("John Doe"),
            (Some("Jane"), Some("Smith")),
        ),
        (
            None,
            Some("Smith"),
            Some("John Doe"),
            (Some("John"), Some("Smith")),
        ),
        (
            Some("Jane"),
            None,
            Some("John Doe"),
            (Some("Jane"), Some("Doe")),
        ),
        (
            Some(" "),
            None,
            Some("John Michael Doe"),
            (Some("John Michael"), Some("Doe")),
        ),
        (None, None, Some("Cher"), (Some("Cher"), None)),
        (Some("Jane"), None, Some("Cher"), (Some("Jane"), None)),
        (
            None,
            Some("Smith"),
            Some("Cher"),
            (Some("Cher"), Some("Smith")),
        ),
        (None, None, None, (None, None)),
        (Some("Jane"), None, Some(" "), (Some("Jane"), None)),
    ] {
        let secret = |value: &str| Secret::new(value.to_owned());
        let (first, last) = billing_names(first.map(secret), last.map(secret), holder.map(secret));
        let first = first.map(|name| name.expose());
        let last = last.map(|name| name.expose());
        assert_eq!((first.as_deref(), last.as_deref()), expected);
    }
}

#[test]
fn airline_leg_uses_operating_fields_only() {
    let mut leg = segment(Some(1), "101");
    leg.marketing_carrier_code = Some("XX".to_owned());
    leg.operating_carrier_code = Some(" AI ".to_owned());
    leg.operating_flight_number = Some(" 202 ".to_owned());
    assert_eq!(
        nuvei_airline_carrier_and_number(Some(&leg)),
        (Some("AI"), Some("202"))
    );

    leg.operating_carrier_code = Some(" ".to_owned());
    assert_eq!(
        nuvei_airline_carrier_and_number(Some(&leg)),
        (None, Some("202"))
    );

    leg.operating_carrier_code = Some("AI".to_owned());
    leg.operating_flight_number = None;
    assert_eq!(
        nuvei_airline_carrier_and_number(Some(&leg)),
        (Some("AI"), None)
    );
    assert_eq!(nuvei_airline_carrier_and_number(None), (None, None));
}

#[test]
fn billing_state_formats_the_supplied_iso_code_up_to_five_characters() {
    let email = Email::try_from("test@example.com".to_owned()).expect("valid test email");
    for (country, supplied, normalized, expected) in [
        (CountryAlpha2::US, "US-AL", "AL", Some("US-AL")),
        (CountryAlpha2::US, "US-ABC", "ABC", None),
        (CountryAlpha2::IN, "IN-KA", "KA", Some("IN-KA")),
    ] {
        let state = StateDetails::foreign_try_from((
            Some(Secret::new("California".to_owned())),
            Some(Secret::new(supplied.to_owned())),
            Some(country),
        ))
        .expect("valid supplied ISO code");
        assert_eq!(
            state.code().cloned().map(|code| code.expose()).as_deref(),
            Some(normalized)
        );

        let resource = payment_with_billing(Some(country), Some(state));
        let address = get_required_billing_address(
            &resource,
            Some(email.clone()),
            Some(Secret::new("Jane Doe".to_owned())),
            None,
        )
        .expect("complete billing address");
        assert_eq!(address.state.map(|code| code.expose()).as_deref(), expected);
    }
}

#[test]
fn billing_state_normalizes_names_and_enforces_five_character_cap() {
    let email = Email::try_from("test@example.com".to_owned()).expect("valid test email");
    for (country, state, expected) in [
        (
            CountryAlpha2::US,
            StateDetails::from_name(Secret::new("California".to_owned())),
            Some("US-CA"),
        ),
        (
            CountryAlpha2::US,
            StateDetails::from_code(Secret::new("ABCDE".to_owned())),
            Some("ABCDE"),
        ),
        (
            CountryAlpha2::US,
            StateDetails::from_code(Secret::new("ABCDEF".to_owned())),
            None,
        ),
        (
            CountryAlpha2::IN,
            StateDetails::from_name(Secret::new("Karnataka".to_owned())),
            Some("IN-KA"),
        ),
    ] {
        let resource = payment_with_billing(Some(country), Some(state));
        let address = get_required_billing_address(
            &resource,
            Some(email.clone()),
            Some(Secret::new("Jane Doe".to_owned())),
            None,
        )
        .expect("complete billing address");
        let state = address.state.map(|value| value.expose());
        assert_eq!(state.as_deref(), expected);
    }
}

#[test]
fn billing_country_prefers_customer_country_and_falls_back_to_merchant_country() {
    let email = Email::try_from("test@example.com".to_owned()).expect("valid test email");
    for (billing_country, expected) in [
        (Some(CountryAlpha2::US), CountryAlpha2::US),
        (None, CountryAlpha2::GB),
    ] {
        let resource = payment_with_billing(billing_country, None);
        let address = get_required_billing_address(
            &resource,
            Some(email.clone()),
            Some(Secret::new("Jane Doe".to_owned())),
            Some(CountryAlpha2::GB),
        )
        .expect("billing or merchant country is available");
        assert_eq!(address.country, expected);
    }

    let error =
        get_required_billing_address(&payment_with_billing(None, None), Some(email), None, None)
            .expect_err("billing country is required without a merchant country");
    assert!(matches!(
        error.current_context(),
        IntegrationError::MissingRequiredField {
            field_name: "billing_address.country",
            ..
        }
    ));
}

#[test]
fn payment_billing_allows_missing_names_after_cardholder_fallback() {
    let resource = payment_with_billing(Some(CountryAlpha2::US), None);
    let email = Email::try_from("test@example.com".to_owned()).expect("valid test email");
    for holder in [None, Some("Cher")] {
        let address = get_required_billing_address(
            &resource,
            Some(email.clone()),
            holder.map(|name| Secret::new(name.to_owned())),
            None,
        )
        .expect("billing names are optional for payment");
        assert_eq!(
            address.first_name.map(|name| name.expose()).as_deref(),
            holder
        );
        assert!(address.last_name.is_none());
    }
}

fn payment_with_billing(
    country: Option<CountryAlpha2>,
    state: Option<StateDetails>,
) -> PaymentFlowData {
    let billing = Address {
        address: Some(AddressDetails {
            country,
            state,
            ..Default::default()
        }),
        ..Default::default()
    };
    PaymentFlowData {
        merchant_id: Default::default(),
        customer_id: None,
        connector_customer: None,
        payment_id: String::new(),
        attempt_id: String::new(),
        status: AttemptStatus::Pending,
        payment_method: PaymentMethod::Card,
        payment_method_type: None,
        description: None,
        return_url: None,
        address: PaymentAddress::new(None, Some(billing), None, None),
        auth_type: AuthenticationType::ThreeDs,
        connector_feature_data: None,
        captured_money: None,
        capturable_money: None,
        money: None,
        access_token: None,
        session_token: None,
        reference_id: None,
        connector_order_id: None,
        preprocessing_id: None,
        connector_api_version: None,
        connector_request_reference_id: String::new(),
        test_mode: None,
        connector_http_status_code: None,
        connector_response_headers: None,
        external_latency: None,
        connectors: Default::default(),
        raw_connector_response: None,
        typed_connector_response: None,
        raw_connector_request: None,
        typed_connector_request: None,
        vault_headers: None,
        connector_response: None,
        recurring_mandate_payment_data: None,
        order_details: None,
        authorized_money: None,
        l2_l3_data: None,
        merchant_request_id: None,
        sender_payment_instrument_id: None,
        connector_returned_payment_method_details: None,
        settlement_status: None,
        raw_connector_status: None,
    }
}

fn dispute_status_for(code: &str) -> Result<common_enums::DisputeStatus, String> {
    let chargeback: super::transformers::ChargebackData = serde_json::from_value(json!({
        "Amount": 10.0,
        "Currency": "USD",
        "ReportedAmount": 10.0,
        "ReportedCurrency": "USD",
        "DisputeUnifiedStatusCode": code,
    }))
    .map_err(|e| format!("chargeback does not deserialize: {e}"))?;
    super::transformers::get_dispute_status(&chargeback).map_err(|e| format!("{e:?}"))
}

#[test]
fn closed_recall_chargeback_is_cancelled() {
    assert_eq!(
        dispute_status_for("FC-CLSD-RCL"),
        Ok(common_enums::DisputeStatus::DisputeCancelled)
    );
}

#[test]
fn collaboration_and_inquiry_rejections_are_challenged() {
    for code in ["MCC-M-RJCT", "MCC-A-RJCT", "INQ-A-RJCT"] {
        assert_eq!(
            dispute_status_for(code),
            Ok(common_enums::DisputeStatus::DisputeChallenged),
            "{code}"
        );
    }
}

#[test]
fn partial_inquiry_refund_is_accepted() {
    assert_eq!(
        dispute_status_for("INQ-M-P-RFND"),
        Ok(common_enums::DisputeStatus::DisputeAccepted)
    );
}

#[test]
fn inquiry_update_still_has_no_dispute_status() {
    assert!(dispute_status_for("INQ-UPD").is_err());
}

#[test]
fn rejected_and_unavailable_challenge_results_are_failed() {
    use super::transformers::NuveiAcsTransStatus;
    for status in ["N", "R", "U"] {
        let parsed: NuveiAcsTransStatus =
            serde_json::from_value(json!(status)).expect("transStatus deserializes");
        assert_eq!(parsed, NuveiAcsTransStatus::Failed, "{status}");
    }
    let attempted: NuveiAcsTransStatus =
        serde_json::from_value(json!("A")).expect("transStatus deserializes");
    assert_eq!(attempted, NuveiAcsTransStatus::Unknown);
}

#[test]
fn verify_webhook_source_returns_false_for_signed_payment_dmn_and_swapped_transaction_id() {
    use domain_types::connector_types::{ConnectorWebhookSecrets, RequestDetails};
    use domain_types::payment_method_data::DefaultPCIHolder;
    use interfaces::webhooks::IncomingWebhook;
    use std::collections::HashMap;

    let connector = super::Nuvei::<DefaultPCIHolder>::new();
    let secret = ConnectorWebhookSecrets {
        secret: b"AJHFH9349JASFJHADJ9834".to_vec(),
        additional_secret: None,
    };

    // Official Nuvei doc example payment DMN with a valid advanceResponseChecksum.
    let valid_body = "ppp_status=OK&totalAmount=115&currency=USD&productId=Your+Product&merchant_id=0&merchant_site_id=0&payment_method=cc_card&ErrCode=0&ExErrCode=0&responseTimeStamp=2020-11-13.13%3A22%3A34&PPP_TransactionID=3453459&TransactionID=2110000000004302220&Status=APPROVED&transactionType=Sale&advanceResponseChecksum=38bf02c7d1995290e41a90ac90c15b6d0d5063e291248bb69cdd2b31261bfb86";
    let swapped_id_body = valid_body.replace(
        "TransactionID=2110000000004302220",
        "TransactionID=9999999999999999999",
    );

    for body in [valid_body, swapped_id_body.as_str()] {
        let request = RequestDetails {
            method: domain_types::connector_types::HttpMethod::Post,
            uri: Some("/webhooks/nuvei".to_string()),
            headers: HashMap::new(),
            query_params: None,
            body: body.as_bytes().to_vec(),
        };
        let verified = connector
            .verify_webhook_source(request, Some(secret.clone()), None)
            .expect("verification should succeed with false");
        assert!(
            !verified,
            "payment DMN must never be marked source_verified"
        );
    }

    // Also returns false even when no webhook secret is provided.
    let no_secret_request = RequestDetails {
        method: domain_types::connector_types::HttpMethod::Post,
        uri: Some("/webhooks/nuvei".to_string()),
        headers: HashMap::new(),
        query_params: None,
        body: valid_body.as_bytes().to_vec(),
    };
    let verified = connector
        .verify_webhook_source(no_secret_request, None, None)
        .expect("payment DMN should return false without requiring a secret");
    assert!(!verified);
}

#[test]
fn verify_webhook_source_verifies_chargeback_dmn_against_raw_body() {
    use domain_types::connector_types::{ConnectorWebhookSecrets, RequestDetails};
    use domain_types::payment_method_data::DefaultPCIHolder;
    use interfaces::webhooks::IncomingWebhook;
    use std::collections::HashMap;

    let connector = super::Nuvei::<DefaultPCIHolder>::new();
    let secret = ConnectorWebhookSecrets {
        secret: b"AJHFH9349JASFJHADJ9834".to_vec(),
        additional_secret: None,
    };

    // Exact raw bytes (including key ordering) matching Nuvei chargeback Checksum header.
    let raw_body = r#"{"ClientId":12125,"ClientName":"newClient23","EventType":"Chargeback","EventDateUTC":"2026-02-04T09:32:07.445Z","EventCorrelationId":"vrol:5518150360:2602040932069389","Chargeback":{"Date":"2026-01-03T20:33:18.021Z","ChargebackStatusCategory":null,"Type":"Chargeback","Status":"First Chargeback is closed in card holder favour","Amount":45.24,"Currency":"EUR","ReportedAmount":45.24,"ReportedCurrency":"EUR","ISOCurrency":"EUR","ChargebackReason":"10.4 - Other Fraud-Card Absent Environment","ReasonMessage":"Other Fraud-Card Absent Environment","DisputeDueDate":"2026-03-04T09:32:07.445Z","ChargebackReasonCategory":"Fraud","DisputeId":"Mjg0MDI0MnwyMDI2LTAxLTAzIDIwOjMzOjE4LjAyMTM1OTc=","DisputeEventId":"NTEwNjQ0N3wyMDI2LTAyLTA0IDA5OjMyOjA3LjA1MjQ1Nzk=","DisputeUnifiedStatusCode":"FC-CLSD-CHF"},"TransactionDetails":{"TransactionId":2110000000017245577,"TransactionDate":"2025-12-14T21:48:21.437Z","ClientUniqueId":"V123456789b5a","AcquirerName":"Nuvei Demo Bank","MaskedCardNumber":"123456******1234","Arn":"05295314304000000000142"}}"#;

    let valid_headers = HashMap::from([(
        "checksum".to_string(),
        "c7e85ea16525951c2de63743756ba499780c45a5764ceea6c6f095a28e9c430c".to_string(),
    )]);
    let valid_request = RequestDetails {
        method: domain_types::connector_types::HttpMethod::Post,
        uri: Some("/webhooks/nuvei".to_string()),
        headers: valid_headers,
        query_params: None,
        body: raw_body.as_bytes().to_vec(),
    };
    assert!(connector
        .verify_webhook_source(valid_request, Some(secret.clone()), None)
        .expect("chargeback verification should succeed"));

    let bad_headers = HashMap::from([("checksum".to_string(), "00".repeat(32))]);
    let bad_request = RequestDetails {
        method: domain_types::connector_types::HttpMethod::Post,
        uri: Some("/webhooks/nuvei".to_string()),
        headers: bad_headers,
        query_params: None,
        body: raw_body.as_bytes().to_vec(),
    };
    assert!(!connector
        .verify_webhook_source(bad_request, Some(secret), None)
        .expect("invalid chargeback checksum should return false"));
}
