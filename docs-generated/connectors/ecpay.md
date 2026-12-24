# Ecpay

<!--
This file is auto-generated. Do not edit by hand.
Source: data/field_probe/ecpay.json
Regenerate: python3 scripts/generators/docs/generate.py ecpay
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
        ecpay=payment_pb2.EcpayConfig(
            merchant_id=payment_methods_pb2.SecretString(value="YOUR_MERCHANT_ID"),
            hash_key=payment_methods_pb2.SecretString(value="YOUR_HASH_KEY"),
            hash_iv=payment_methods_pb2.SecretString(value="YOUR_HASH_IV"),
            credit_check_code=payment_methods_pb2.SecretString(value="YOUR_CREDIT_CHECK_CODE"),
            base_url="YOUR_BASE_URL",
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
    connector: Connector.ECPAY,
    environment: Environment.SANDBOX,
    auth: {
        ecpay: {
            merchantId: { value: 'YOUR_MERCHANT_ID' },
            hashKey: { value: 'YOUR_HASH_KEY' },
            hashIv: { value: 'YOUR_HASH_IV' },
            creditCheckCode: { value: 'YOUR_CREDIT_CHECK_CODE' },
            baseUrl: 'YOUR_BASE_URL',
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
            .setEcpay(EcpayConfig.newBuilder()
                .setMerchantId(SecretString.newBuilder().setValue("YOUR_MERCHANT_ID").build())
                .setHashKey(SecretString.newBuilder().setValue("YOUR_HASH_KEY").build())
                .setHashIv(SecretString.newBuilder().setValue("YOUR_HASH_IV").build())
                .setCreditCheckCode(SecretString.newBuilder().setValue("YOUR_CREDIT_CHECK_CODE").build())
                .setBaseUrl("YOUR_BASE_URL")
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
            config: Some(connector_specific_config::Config::Ecpay(EcpayConfig {
                merchant_id: Some(hyperswitch_masking::Secret::new("YOUR_MERCHANT_ID".to_string())),  // Authentication credential
                hash_key: Some(hyperswitch_masking::Secret::new("YOUR_HASH_KEY".to_string())),  // Authentication credential
                hash_iv: Some(hyperswitch_masking::Secret::new("YOUR_HASH_IV".to_string())),  // Authentication credential
                credit_check_code: Some(hyperswitch_masking::Secret::new("YOUR_CREDIT_CHECK_CODE".to_string())),  // Authentication credential
                base_url: Some("https://sandbox.example.com".to_string()),  // Base URL for API calls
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
| [PaymentService.Capture](#paymentservicecapture) | Payments | `PaymentServiceCaptureRequest` |
| [PaymentService.Get](#paymentserviceget) | Payments | `PaymentServiceGetRequest` |
| [EventService.HandleEvent](#eventservicehandleevent) | Events | `EventServiceHandleRequest` |
| [EventService.ParseEvent](#eventserviceparseevent) | Events | `EventServiceParseRequest` |
| [PaymentService.Refund](#paymentservicerefund) | Payments | `PaymentServiceRefundRequest` |
| [RefundService.Get](#refundserviceget) | Refunds | `RefundServiceGetRequest` |
| [PaymentService.Void](#paymentservicevoid) | Payments | `PaymentServiceVoidRequest` |

### Payments

#### PaymentService.Capture

Finalize an authorized payment by transferring funds. Captures the authorized amount to complete the transaction and move funds to your merchant account.

| | Message |
|---|---------|
| **Request** | `PaymentServiceCaptureRequest` |
| **Response** | `PaymentServiceCaptureResponse` |

**Examples:** [Python](../../examples/ecpay/ecpay.py) · [TypeScript](../../examples/ecpay/ecpay.ts#L114) · [Kotlin](../../examples/ecpay/ecpay.kt#L90) · [Rust](../../examples/ecpay/ecpay.rs)

#### PaymentService.Get

Retrieve current payment status from the payment processor. Enables synchronization between your system and payment processors for accurate state tracking.

| | Message |
|---|---------|
| **Request** | `PaymentServiceGetRequest` |
| **Response** | `PaymentServiceGetResponse` |

**Examples:** [Python](../../examples/ecpay/ecpay.py) · [TypeScript](../../examples/ecpay/ecpay.ts#L123) · [Kotlin](../../examples/ecpay/ecpay.kt#L100) · [Rust](../../examples/ecpay/ecpay.rs)

#### PaymentService.Refund

Process a partial or full refund for a captured payment. Returns funds to the customer when goods are returned or services are cancelled.

| | Message |
|---|---------|
| **Request** | `PaymentServiceRefundRequest` |
| **Response** | `RefundResponse` |

**Examples:** [Python](../../examples/ecpay/ecpay.py) · [TypeScript](../../examples/ecpay/ecpay.ts#L150) · [Kotlin](../../examples/ecpay/ecpay.kt#L139) · [Rust](../../examples/ecpay/ecpay.rs)

#### PaymentService.Void

Cancel an authorized payment that has not been captured. Releases held funds back to the customer's payment method when a transaction cannot be completed.

| | Message |
|---|---------|
| **Request** | `PaymentServiceVoidRequest` |
| **Response** | `PaymentServiceVoidResponse` |

**Examples:** [Python](../../examples/ecpay/ecpay.py) · [TypeScript](../../examples/ecpay/ecpay.ts) · [Kotlin](../../examples/ecpay/ecpay.kt#L166) · [Rust](../../examples/ecpay/ecpay.rs)

### Refunds

#### RefundService.Get

Retrieve refund status from the payment processor. Tracks refund progress through processor settlement for accurate customer communication.

| | Message |
|---|---------|
| **Request** | `RefundServiceGetRequest` |
| **Response** | `RefundResponse` |

**Examples:** [Python](../../examples/ecpay/ecpay.py) · [TypeScript](../../examples/ecpay/ecpay.ts#L159) · [Kotlin](../../examples/ecpay/ecpay.kt#L149) · [Rust](../../examples/ecpay/ecpay.rs)
