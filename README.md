<div align="center">


# Hyperswitch Prism

**One integration. Any payment processor.**
**Switch processors with few lines of code.**

<p align="center">
  <img src="./routing_demo.gif" alt="Switch processors with few lines of code" />
  <br/>
</p>

[![License: Apache 2.0](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](https://opensource.org/licenses/Apache-2.0)


[Website](https://hyperswitch.io/prism) · [Documentation](https://docs.hyperswitch.io/integrations/prism/prism) · [Slack Community](https://join.slack.com/t/hyperswitch-io/shared_invite/zt-362xmn7hg-ujdw8Wvx_~BgNTLrCcdCPw)

</div>


## What is Prism?

Prism is a stateless, unified connector library to connect with any payment processor. It is extracted out of the hardened integrations through continuous testing & iterative bug fixing over years of usage within [Juspay Hyperswitch](https://github.com/juspay/hyperswitch).


### Why are payment processor integrations such a big deal?

Every payment processor has diverse APIs, error codes, authentication methods, pdf documents to read, and behavioural differences between the actual environment and documented specs. 

A small mistake or oversight can create a huge financial impact for businesses accepting payments. Thousands of enterprises around the world have gone through this learning curve and iterated and fixed payment systems over many years. All such fixes/improvements/iterations are locked-in as tribal knowledge into Enterprise Payment Platforms and SaaS Payment Orchestration solutions. 

Hence, **Prism** - to open up payment diversity to the entire world as a simple, lightweight, zero lock-in, developer friendly payments library.

**Prism is extracted, built and maintained by the team behind [Juspay Hyperswitch](https://github.com/juspay/hyperswitch) - the open-source payments platform with 40K+ Github stars and used by leading enterprise merchants around the world.**

**Note:** In all honesty, payments are not more complicated than database drivers. It is simply just that the industry has not arrived at a standard (and it never will!!).


## What does Prism do well?
- **One request schema** for every payment. The same authorize call works against Stripe, Adyen and many more without additional lines of code.
- **Stateless. No database, no stored PII.** Credentials are not stored/ logged by the library. It lives only up to the lifetime of your HTTP client.
- **PCI scope reduction.** The card data flowing/ not flowing into the library is your choice. You can choose to leverage any payment processor vault or your own PCI certified vault. Nothing is logged or stored by the library.


## Integrations - Status

Prism supports **multiple connectors** with varying levels of payment method and flow coverage. Each connector is continuously tested against real sandbox/ production environments.

**Legend:** ✓ Supported | x Not Supported | ⚠ In Progress | ? Needs Validation

| Status | Description |
|--------|-------------|
| ✓ | Fully implemented and tested |
| x | Not applicable or unsupported by processor |
| ⚠ | Implementation in progress or partial |
| ? | Implementation needs validation against live environment |

**[View Complete Connector Coverage →](https://github.com/juspay/hyperswitch-prism/blob/main/docs-generated/all_connector.md)**

## What Prism does not do (yet)?
- **Built-in vault or tokenization service.** This is a design choice. You may bring your own vault, or use the payment processor's vault.
- **Retry or routing logic.** It lives in [Juspay Hyperswitch](https://github.com/juspay/hyperswitch). Prism is only the transformation layer.
- **Beyond payments.** The diversity exists beyond payments - in subscriptions, fraud, tax, payouts. And it is our aspiration, to evolve Prism into a stateless commerce library.

## Architecture
A very high level overview of the Prism architecture and components. To understand more [refer docs](https://docs.hyperswitch.io/integrations/prism/architecture)

```
┌─────────────────────────────────────────────────────────────────┐
│                        Your Application                         │
└───────────────────────────────┬─────────────────────────────────┘
                                │
                                ▼
┌─────────────────────────────────────────────────────────────────┐
│                         Prism Library                           │
│     (Type-safe, idiomatic interface, Multi-language SDK)        │
└────────────────────────────────┬────────────────────────────────┘
                                 │
                                 ▼
         ┌───────────────────────┼───────────────────────┬───────────────────────┐
         ▼                       ▼                       ▼                       ▼
   ┌──────────┐           ┌──────────┐           ┌──────────┐           ┌──────────┐
   │  Stripe  │           │  Adyen   │           │ Braintree│           │ + more   │
   └──────────┘           └──────────┘           └──────────┘           └──────────┘
```

---

## 🚀 Quick Start

**Before integrating**, read the SDK guide for your language — it covers connector authentication configs, required fields per connector, sandbox test cards, status codes, and common runtime pitfalls.
>
> | Language | SDK Integration Guide |
> |----------|-----------------------|
> | **Python** | [sdk/python/README.md](./sdk/python/README.md) |
> | **Node.js** | [sdk/javascript/README.md](./sdk/javascript/README.md) |
> | **Java** | [sdk/java/README.md](./sdk/java/README.md) |
> | **Rust** | [sdk/rust](./sdk/rust) |
>
**Demo Application**: Checkout the [E-Commerce Demo](./demo/e-commerce) for a complete working example with Stripe and Adyen integration.

### Install the Prism Library

Start by installing the library in the language of your choice.
<!-- tabs:start -->

#### **Node.js**

```bash
npm install hyperswitch-prism
```

#### **Python**

```bash
pip install hyperswitch-prism
```

#### **Java/Kotlin**

Add to your `pom.xml`:

```xml
<dependency>
    <groupId>io.hyperswitch</groupId>
    <artifactId>prism</artifactId>
    <version>0.0.4</version>
</dependency>
```

For detailed installation instructions, see [Installation Guide](./getting-started/installation.md).

---

### Make a Payment

<!-- tabs:start -->

#### **Node.js**

```typescript
import { PaymentClient, types, IntegrationError, ConnectorError } from 'hyperswitch-prism';

let config: types.ConnectorConfig = {
    connectorConfig: {
        stripe: {
            apiKey: { value: "sk_test_" }
        }
    }
}

const main = async () => {
    try {
        let client = new PaymentClient(config)
        let request: types.PaymentServiceAuthorizeRequest = {
            merchantTransactionId: "authorize_123",
            amount: {
                minorAmount: 1000, // $10.00
                currency: types.Currency.USD,
            },
            captureMethod: types.CaptureMethod.AUTOMATIC,
            paymentMethod: {
                card: {
                    cardNumber: { value: "4111111111111111" },
                    cardExpMonth: { value: "12" },
                    cardExpYear: { value: "2050" },
                    cardCvc: { value: "123" },
                    cardHolderName: { value: "Test User" },
                },
            },
            authType: types.AuthenticationType.NO_THREE_DS,
            address: {},
            orderDetails: [],
        }
        let response: types.PaymentServiceAuthorizeResponse = await client.authorize(request);
        switch (response.status) {
            case types.PaymentStatus.CHARGED:
                console.log("success");
                break;
            default:
                console.error("failed");
        }
    } catch (e: any) {
        //handle error
    }
  }

main()
```


## 🤖 Building with AI Assistants

If you are building with AI assistants, point at the `curl` to fetch the complete SDK reference:

> ```bash
> curl -fsSL https://raw.githubusercontent.com/juspay/hyperswitch-prism/main/llm/llm.txt
> ```

This file contains complete SDK documentation including installation, payment operations, error handling, connector configuration, field probe data, and examples for all payment processors.

## 🔄 Routing between Payment Providers

Once the basic plumbing is implemented you can leverage Prism's core benefit - **switch payment providers by changing one line**.

```typescript
  // Routing rule: EUR -> Adyen, USD -> Stripe
  const currency = types.Currency.USD;

  let stripeConfig: types.ConnectorConfig = {
      connectorConfig: {
          stripe: {
              apiKey: { value: process.env.STRIPE_API_KEY! }
          }
      }
  }

  let adyenConfig: types.ConnectorConfig = {
      connectorConfig: {
          adyen: {
              apiKey: { value: process.env.ADYEN_API_KEY! },
              merchantAccount: { value: process.env.ADYEN_MERCHANT_ACCOUNT! }
          }
      }
  }

  const config = currency === types.Currency.EUR ? adyenConfig : stripeConfig;
  const client = new PaymentClient(config);

  // Authorize call from previous step
```

You may just swap the client with any business rules and smart retry logic for payment processor routing. Each flow uses the same unified schema regardless of the underlying processor's API differences.

If you wish to learn more about routing logic and smart retries, you can checkout [intelligent routing](https://docs.hyperswitch.io/explore-hyperswitch/workflows/intelligent-routing) and [smart retries](https://docs.hyperswitch.io/explore-hyperswitch/workflows/smart-retries). It can help configure and manage diverse payment acceptance setup, as well as improve conversion rates.

---

## 🔌 Plugins

Ready-made integrations for popular platforms.

| Platform | Package | Description |
|----------|---------|-------------|
| [Medusa](./plugins/medusa) | [`@juspay-tech/medusa-custom-payments`](https://www.npmjs.com/package/@juspay-tech/medusa-custom-payments) | Medusa v2 backend payment provider |
| [Medusa](./plugins/medusa) | [`@juspay-tech/medusa-custom-payments-react`](https://www.npmjs.com/package/@juspay-tech/medusa-custom-payments-react) | React storefront checkout components |

---

## 🐳 Running the gRPC Server (Docker)

Prism also runs as a standalone gRPC server. Multi-arch images (`linux/amd64`, `linux/arm64`) are published to GitHub Container Registry on every nightly tag — [browse the available tags](https://github.com/juspay/hyperswitch-prism/pkgs/container/hyperswitch-prism). `latest` follows the most recent nightly; pin a dated tag for anything you need to reproduce.

```bash
docker run --rm -p 8000:8000 ghcr.io/juspay/hyperswitch-prism:latest
```

The server registers its own descriptors, so [`grpcurl`](https://github.com/fullstorydev/grpcurl) needs no local `.proto` files — it can list the services and print the exact request schema:

```bash
grpcurl -plaintext localhost:8000 grpc.health.v1.Health/Check
# { "status": "SERVING" }

grpcurl -plaintext localhost:8000 list
grpcurl -plaintext localhost:8000 describe types.PaymentService.Authorize
grpcurl -plaintext localhost:8000 describe types.PaymentServiceAuthorizeRequest
```

Connector credentials are sent per request in the `x-connector-config` metadata header, as JSON of the form `{"config":{"Stripe":{"api_key":"sk_test_..."}}}` — it selects the connector and carries its credentials, and the server keeps neither. The proto definitions are in [`crates/types-traits/grpc-api-types/proto`](./crates/types-traits/grpc-api-types/proto).

### Configuration

The image ships `development.toml` (default), `sandbox.toml` and `production.toml`. Pick one with `CS__COMMON__ENVIRONMENT`:

```bash
docker run --rm -p 8000:8000 \
  -e CS__COMMON__ENVIRONMENT=sandbox \
  ghcr.io/juspay/hyperswitch-prism:latest
```

Individual keys are overridden with `CS__<SECTION>__<KEY>` environment variables, for example `CS__SERVER__PORT=9000`. To supply a config of your own, mount it over the one in the image:

```bash
docker run --rm -p 8000:8000 \
  -v "$(pwd)/my-config.toml:/app/config/development.toml:ro" \
  ghcr.io/juspay/hyperswitch-prism:latest
```

### Metrics

Prometheus metrics are served on port `8080`. Publish that port as well if you want to scrape them:

```bash
docker run --rm -p 8000:8000 -p 8080:8080 ghcr.io/juspay/hyperswitch-prism:latest
curl localhost:8080/metrics
```

The endpoint is empty until the server has handled its first request.

The image is also built with the OTLP push pipeline compiled in, disabled by default.
Enable it to push metrics to an OpenTelemetry collector over gRPC:

```bash
docker run --rm -p 8000:8000 \
  -e CS__METRICS__OTEL__ENABLED=true \
  -e CS__METRICS__OTEL__OTEL_EXPORTER_OTLP_ENDPOINT=http://otel-collector:4317 \
  ghcr.io/juspay/hyperswitch-prism:latest
```

The endpoint must be an OTLP gRPC receiver (default port `4317`). Enabling this does
not affect the Prometheus endpoint above.

### Dependency health

Dependency checks are available on demand on the service listener. Use them for
operator diagnostics and keep the regular service health check for Kubernetes probes.

- In gRPC mode, call `ucs.health.v1.DependencyHealthService/Check` with an empty
  request. Inspect the response status field for the health result. A completed
  check returns gRPC OK even when a dependency is unhealthy.
- In HTTP mode, call `GET /health/dependencies`. It returns the same statuses, with
  HTTP 503 when the Kafka or proxy check fails and HTTP 200 otherwise.

`kafka_events` checks that the running event publisher can fetch metadata and
find leaders for its configured event topics. This is a metadata check. It
sends no events.
`proxy_egress` makes an HTTPS GET to Stripe's `/healthcheck`, matching the
Hyperswitch probe target. It uses the shared connector HTTP client with the
configured primary proxy and CA settings. If no HTTPS proxy is configured, it
reports `not_configured`. Any HTTPS response from the
destination establishes reachability. The response includes the destination's
HTTP status separately, including when Stripe returns an error. A timeout or
failed request leaves reachability unconfirmed.

`otel_metrics` reports the latest real OTLP metrics export result from this
instance and the time since its last successful export. The diagnostic reads
local exporter state and does not affect the overall dependency status.

The Kafka and proxy checks run in parallel with a two-second timeout each.
The overall status is `not_configured` when neither check is configured.
An unhealthy Kafka or proxy check includes a failure reason.
Each instance reuses completed results for five seconds. While a result is
being refreshed, a concurrent request receives gRPC `RESOURCE_EXHAUSTED` or
HTTP 429.

---

## 🛠️ Development

### Prerequisites

- Rust 1.70+
- Protocol Buffers (protoc)

### Building from Source

```bash
# Clone the repository
git clone https://github.com/juspay/hyperswitch-prism.git
cd hyperswitch-prism

# Build
cargo build --release

# Run tests
cargo test
```

### Grace workspace (TypeScript dashboard + checkpoint engine)

For the grace/ TypeScript workspace (parity dashboard, AI-assisted connector integration), bootstrap with:

```bash
make grace-workspace
```

This auto-installs pnpm via corepack if needed, then runs the full prereq probe, install, build, and interactive `.env` scaffold. See [`grace/grace-workspace/README.md`](./grace/grace-workspace/README.md) for the full setup story including LLM auth modes (Anthropic OAuth, bare API key, LiteLLM gateway) and runner choice (claude-code vs opencode).

Don't want Node + claude + gh on your host? Use the containerized path instead: `make grace-workspace-docker` builds a self-contained image and starts the supervisor + dashboard + opencode-serve sidecar via docker-compose. Requires `TENXGRACE_PROJECT_ROOT` exported. Full prereqs and limitations in the workspace README's "Docker (alternative entry)" section.

---

## 💻 Platform Support

The `hyperswitch-prism` SDK contains platform-specific native libraries compiled for following platforms and architectures.

| Platform | Architecture |
|----------|--------------|
| macOS (Apple Silicon) | arm64 |
| Linux | x86_64 |

### Reporting Vulnerabilities
Please report security issues to [security@juspay.in](mailto:security@juspay.in).


<div align="center">

Built and maintained by the team at [Juspay hyperswitch](https://hyperswitch.io)

[Website](https://hyperswitch.io/prism) · [Documentation](https://docs.hyperswitch.io/integrations/prism/prism) · [Slack Community](https://join.slack.com/t/hyperswitch-io/shared_invite/zt-362xmn7hg-ujdw8Wvx_~BgNTLrCcdCPw)


</div>
