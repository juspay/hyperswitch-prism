# Dodopayments

<!--
This file is auto-generated. Do not edit by hand.
Source: data/field_probe/dodopayments.json
Regenerate: python3 scripts/generators/docs/generate.py dodopayments
-->

## SDK Configuration

Use this config for all flows in this connector. Replace `YOUR_API_KEY` with your actual credentials.

<table>
<tr><td><b>Python</b></td><td><b>JavaScript</b></td><td><b>Kotlin</b></td><td><b>Rust</b></td></tr>
<tr>
<td valign="top">

<details><summary>Python</summary>

```python
from payments.generated import sdk_config_pb2, payment_pb2, events_pb2, payment_methods_pb2

config = sdk_config_pb2.ConnectorConfig(
    options=sdk_config_pb2.SdkOptions(environment=sdk_config_pb2.Environment.SANDBOX),
    connector_config=payment_pb2.ConnectorSpecificConfig(
        dodopayments=payment_pb2.DodopaymentsConfig(
            api_key=payment_methods_pb2.SecretString(value="YOUR_API_KEY"),
            product_id=payment_methods_pb2.SecretString(value="YOUR_PRODUCT_ID"),
            base_url="YOUR_BASE_URL",
            secondary_base_url="YOUR_SECONDARY_BASE_URL",
            merchant_config_currency="YOUR_MERCHANT_CONFIG_CURRENCY",
            subscription_product_id="YOUR_SUBSCRIPTION_PRODUCT_ID",
        ),
    ),
)

```

</details>

</td>
<td valign="top">

<details><summary>JavaScript</summary>

```javascript
const { PaymentClient } = require('hyperswitch-prism');
const { ConnectorConfig, Environment, Connector } = require('hyperswitch-prism').types;

const config = ConnectorConfig.create({
    connector: Connector.DODOPAYMENTS,
    environment: Environment.SANDBOX,
    auth: {
        dodopayments: {
            apiKey: { value: 'YOUR_API_KEY' },
            productId: { value: 'YOUR_PRODUCT_ID' },
            baseUrl: 'YOUR_BASE_URL',
            secondaryBaseUrl: 'YOUR_SECONDARY_BASE_URL',
            merchantConfigCurrency: 'YOUR_MERCHANT_CONFIG_CURRENCY',
            subscriptionProductId: 'YOUR_SUBSCRIPTION_PRODUCT_ID',
        }
    },
});
```

</details>

</td>
<td valign="top">

<details><summary>Kotlin</summary>

```kotlin
val config = ConnectorConfig.newBuilder()
    .setOptions(SdkOptions.newBuilder().setEnvironment(Environment.SANDBOX).build())
    .setConnectorConfig(
        ConnectorSpecificConfig.newBuilder()
            .setDodopayments(DodopaymentsConfig.newBuilder()
                .setApiKey(SecretString.newBuilder().setValue("YOUR_API_KEY").build())
                .setProductId(SecretString.newBuilder().setValue("YOUR_PRODUCT_ID").build())
                .setBaseUrl("YOUR_BASE_URL")
                .setSecondaryBaseUrl("YOUR_SECONDARY_BASE_URL")
                .setMerchantConfigCurrency("YOUR_MERCHANT_CONFIG_CURRENCY")
                .setSubscriptionProductId("YOUR_SUBSCRIPTION_PRODUCT_ID")
                .build())
            .build()
    )
    .build()
```

</details>

</td>
<td valign="top">

<details><summary>Rust</summary>

```rust
use grpc_api_types::payments::*;
use grpc_api_types::payments::connector_specific_config;

let config = ConnectorConfig {
    connector_config: Some(ConnectorSpecificConfig {
            config: Some(connector_specific_config::Config::Dodopayments(DodopaymentsConfig {
                api_key: Some(hyperswitch_masking::Secret::new("YOUR_API_KEY".to_string())),  // Authentication credential
                product_id: Some(hyperswitch_masking::Secret::new("YOUR_PRODUCT_ID".to_string())),  // Authentication credential
                base_url: Some("https://sandbox.example.com".to_string()),  // Base URL for API calls
                secondary_base_url: Some("https://sandbox.example.com".to_string()),  // Base URL for API calls
                merchant_config_currency: Some("https://sandbox.example.com".to_string()),  // Base URL for API calls
                subscription_product_id: Some("https://sandbox.example.com".to_string()),  // Base URL for API calls
                ..Default::default()
            })),
        }),
    options: Some(SdkOptions {
        environment: Environment::Sandbox.into(),
    }),
};
```

</details>

</td>
</tr>
</table>

## API Reference

| Flow (Service.RPC) | Category | gRPC Request Message |
|--------------------|----------|----------------------|
| [PaymentService.Get](#paymentserviceget) | Payments | `PaymentServiceGetRequest` |
| [EventService.HandleEvent](#eventservicehandleevent) | Events | `EventServiceHandleRequest` |
| [EventService.ParseEvent](#eventserviceparseevent) | Events | `EventServiceParseRequest` |
| [RecurringPaymentService.Charge](#recurringpaymentservicecharge) | Mandates | `RecurringPaymentServiceChargeRequest` |
| [RecurringPaymentService.Revoke](#recurringpaymentservicerevoke) | Mandates | `RecurringPaymentServiceRevokeRequest` |
| [PaymentService.Refund](#paymentservicerefund) | Payments | `PaymentServiceRefundRequest` |
| [RefundService.Get](#refundserviceget) | Refunds | `RefundServiceGetRequest` |

### Payments

#### PaymentService.Get

Retrieve current payment status from the payment processor. Enables synchronization between your system and payment processors for accurate state tracking.

| | Message |
|---|---------|
| **Request** | `PaymentServiceGetRequest` |
| **Response** | `PaymentServiceGetResponse` |

**Examples:** [Python](../../examples/dodopayments/dodopayments.py) · [TypeScript](../../examples/dodopayments/dodopayments.ts#L117) · [Kotlin](../../examples/dodopayments/dodopayments.kt#L72) · [Rust](../../examples/dodopayments/dodopayments.rs)

#### PaymentService.Refund

Process a partial or full refund for a captured payment. Returns funds to the customer when goods are returned or services are cancelled.

| | Message |
|---|---------|
| **Request** | `PaymentServiceRefundRequest` |
| **Response** | `RefundResponse` |

**Examples:** [Python](../../examples/dodopayments/dodopayments.py) · [TypeScript](../../examples/dodopayments/dodopayments.ts#L162) · [Kotlin](../../examples/dodopayments/dodopayments.kt#L152) · [Rust](../../examples/dodopayments/dodopayments.rs)

### Refunds

#### RefundService.Get

Retrieve refund status from the payment processor. Tracks refund progress through processor settlement for accurate customer communication.

| | Message |
|---|---------|
| **Request** | `RefundServiceGetRequest` |
| **Response** | `RefundResponse` |

**Examples:** [Python](../../examples/dodopayments/dodopayments.py) · [TypeScript](../../examples/dodopayments/dodopayments.ts#L171) · [Kotlin](../../examples/dodopayments/dodopayments.kt#L162) · [Rust](../../examples/dodopayments/dodopayments.rs)

### Mandates

#### RecurringPaymentService.Charge

Charge using an existing stored recurring payment instruction. Processes repeat payments for subscriptions or recurring billing without collecting payment details.

| | Message |
|---|---------|
| **Request** | `RecurringPaymentServiceChargeRequest` |
| **Response** | `RecurringPaymentServiceChargeResponse` |

**Examples:** [Python](../../examples/dodopayments/dodopayments.py) · [TypeScript](../../examples/dodopayments/dodopayments.ts#L144) · [Kotlin](../../examples/dodopayments/dodopayments.kt#L111) · [Rust](../../examples/dodopayments/dodopayments.rs)

#### RecurringPaymentService.Revoke

Cancel an existing recurring payment mandate. Stops future automatic charges on customer's stored consent for subscription cancellations.

| | Message |
|---|---------|
| **Request** | `RecurringPaymentServiceRevokeRequest` |
| **Response** | `RecurringPaymentServiceRevokeResponse` |

**Examples:** [Python](../../examples/dodopayments/dodopayments.py) · [TypeScript](../../examples/dodopayments/dodopayments.ts#L153) · [Kotlin](../../examples/dodopayments/dodopayments.kt#L140) · [Rust](../../examples/dodopayments/dodopayments.rs)
