# Pingpong

<!--
This file is auto-generated. Do not edit by hand.
Source: data/field_probe/pingpong.json
Regenerate: python3 scripts/generators/docs/generate.py pingpong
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
        pingpong=payment_pb2.PingpongConfig(
            acc_id=payment_methods_pb2.SecretString(value="YOUR_ACC_ID"),
            client_id=payment_methods_pb2.SecretString(value="YOUR_CLIENT_ID"),
            secret_salt=payment_methods_pb2.SecretString(value="YOUR_SECRET_SALT"),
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
    connector: Connector.PINGPONG,
    environment: Environment.SANDBOX,
    auth: {
        pingpong: {
            accId: { value: 'YOUR_ACC_ID' },
            clientId: { value: 'YOUR_CLIENT_ID' },
            secretSalt: { value: 'YOUR_SECRET_SALT' },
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
            .setPingpong(PingpongConfig.newBuilder()
                .setAccId(SecretString.newBuilder().setValue("YOUR_ACC_ID").build())
                .setClientId(SecretString.newBuilder().setValue("YOUR_CLIENT_ID").build())
                .setSecretSalt(SecretString.newBuilder().setValue("YOUR_SECRET_SALT").build())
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
            config: Some(connector_specific_config::Config::Pingpong(PingpongConfig {
                acc_id: Some(hyperswitch_masking::Secret::new("YOUR_ACC_ID".to_string())),  // Authentication credential
                client_id: Some(hyperswitch_masking::Secret::new("YOUR_CLIENT_ID".to_string())),  // Authentication credential
                secret_salt: Some(hyperswitch_masking::Secret::new("YOUR_SECRET_SALT".to_string())),  // Authentication credential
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

### Payments

#### PaymentService.Capture

Finalize an authorized payment by transferring funds. Captures the authorized amount to complete the transaction and move funds to your merchant account.

| | Message |
|---|---------|
| **Request** | `PaymentServiceCaptureRequest` |
| **Response** | `PaymentServiceCaptureResponse` |

**Examples:** [Python](../../examples/pingpong/pingpong.py) · [TypeScript](../../examples/pingpong/pingpong.ts#L92) · [Kotlin](../../examples/pingpong/pingpong.kt#L80) · [Rust](../../examples/pingpong/pingpong.rs)

#### PaymentService.Get

Retrieve current payment status from the payment processor. Enables synchronization between your system and payment processors for accurate state tracking.

| | Message |
|---|---------|
| **Request** | `PaymentServiceGetRequest` |
| **Response** | `PaymentServiceGetResponse` |

**Examples:** [Python](../../examples/pingpong/pingpong.py) · [TypeScript](../../examples/pingpong/pingpong.ts#L101) · [Kotlin](../../examples/pingpong/pingpong.kt#L90) · [Rust](../../examples/pingpong/pingpong.rs)

#### PaymentService.Refund

Process a partial or full refund for a captured payment. Returns funds to the customer when goods are returned or services are cancelled.

| | Message |
|---|---------|
| **Request** | `PaymentServiceRefundRequest` |
| **Response** | `RefundResponse` |

**Examples:** [Python](../../examples/pingpong/pingpong.py) · [TypeScript](../../examples/pingpong/pingpong.ts#L128) · [Kotlin](../../examples/pingpong/pingpong.kt#L129) · [Rust](../../examples/pingpong/pingpong.rs)
