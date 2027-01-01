# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 2026.03.04.0

### Features

- **connector:**
  - [Adyen] Add Apple pay and Google pay Decrypt for Adyen ([#509](https://github.com/juspay/connector-service/pull/509)) ([`ada0603`](https://github.com/juspay/connector-service/commit/ada06037ada6e62f18bb270dfa3e0366aeb49720))
  - [Truelayer] Integrate OpenBankingUK flows ([#519](https://github.com/juspay/connector-service/pull/519)) ([`40eb645`](https://github.com/juspay/connector-service/commit/40eb64581346db3fd0e4c9424160fdc7ef4218bc))
- Ach bankdebit integration for bluesnap ([#552](https://github.com/juspay/connector-service/pull/552)) ([`d1ed349`](https://github.com/juspay/connector-service/commit/d1ed349a8b5d86ae011a1c76ed511b7ccb836c65))
- Ach bankdebit integration for nuvei ([#551](https://github.com/juspay/connector-service/pull/551)) ([`28cd250`](https://github.com/juspay/connector-service/commit/28cd250652e4d5b6eba50eb4a8205627dd76221d))

**Full Changelog:** [`2026.03.03.0...2026.03.04.0`](https://github.com/juspay/connector-service/compare/2026.03.03.0...2026.03.04.0)

- - -

## 2027.01.01.0

### Features

- **connector:** [PeachpaymentsS2s] add payment and refund flows ([#2969](https://github.com/juspay/connector-service/pull/2969)) ([`b35ed4c`](https://github.com/juspay/connector-service/commit/b35ed4ce5804fb451005f35ef5fdb50c11457487))

### Bug Fixes

- **framework:** Route vault responses by connector status ([#3138](https://github.com/juspay/connector-service/pull/3138)) ([`9e2a1d2`](https://github.com/juspay/connector-service/commit/9e2a1d20b71d773420f8225b9300b5de31c77780))

**Full Changelog:** [`2026.12.31.0...2027.01.01.0`](https://github.com/juspay/connector-service/compare/2026.12.31.0...2027.01.01.0)

- - -

## 2026.12.31.0

### Features

- **connector:** [rapidconnect] add card, apple pay and google Pay ([#3040](https://github.com/juspay/connector-service/pull/3040)) ([`67dde82`](https://github.com/juspay/connector-service/commit/67dde82ac72047f230f00ce60b1766bfa0f3637c))

### Bug Fixes

- Handle Fiserv Commerce Hub rate-limit responses ([#3129](https://github.com/juspay/connector-service/pull/3129)) ([`dab5409`](https://github.com/juspay/connector-service/commit/dab5409ab302ea98613cb446d44dea3b9eeb35b5))

**Full Changelog:** [`2026.12.30.0...2026.12.31.0`](https://github.com/juspay/connector-service/compare/2026.12.30.0...2026.12.31.0)

- - -

## 2026.12.30.0

### Features

- **connector:** [Paysafe] add wallet payout mappings and sync ([#3034](https://github.com/juspay/connector-service/pull/3034)) ([`9865dd9`](https://github.com/juspay/connector-service/commit/9865dd9b2f712178a2948264cb03b818edb1c756))

### Bug Fixes

- **clippy:** Resolve rust 1.101 clippy lints across the workspace ([#3131](https://github.com/juspay/connector-service/pull/3131)) ([`0fa952f`](https://github.com/juspay/connector-service/commit/0fa952f45d30668be3a8fb966a60f24293ca01d3))

### Testing

- **connector:** [Worldpayxml] add e2e and regression coverage ([#3132](https://github.com/juspay/connector-service/pull/3132)) ([`c85ae68`](https://github.com/juspay/connector-service/commit/c85ae68c934dd2a5da797aad7e0438b8731e89ea))

**Full Changelog:** [`2026.12.24.1...2026.12.30.0`](https://github.com/juspay/connector-service/compare/2026.12.24.1...2026.12.30.0)

- - -

## 2026.12.24.1

### Features

- **connector:** [ClearSaleBR] add ELO card network support ([#3117](https://github.com/juspay/connector-service/pull/3117)) ([`e6797e9`](https://github.com/juspay/connector-service/commit/e6797e94e2dc9ab239f8a05093662f65d9e8a6f9))

### Bug Fixes

- **e2e:** Preserve the Hyperswitch API base path ([#3094](https://github.com/juspay/connector-service/pull/3094)) ([`162a71d`](https://github.com/juspay/connector-service/commit/162a71d3857da2ded477fb0fdb227d957f121709))
- **grabpay:** Set terminal attempt_status on Authenticate HTTP errors ([#3123](https://github.com/juspay/connector-service/pull/3123)) ([`7a17518`](https://github.com/juspay/connector-service/commit/7a17518c72d62524fcdce2ae692a6e2a386a8230))

**Full Changelog:** [`2026.12.24.0...2026.12.24.1`](https://github.com/juspay/connector-service/compare/2026.12.24.0...2026.12.24.1)

- - -

## 2026.12.24.0

### Features

- **connector:** [RedDot] acquirer CYBERSOURCE/OTHERS enum list ([#3115](https://github.com/juspay/connector-service/pull/3115)) ([`e18288b`](https://github.com/juspay/connector-service/commit/e18288b9b9720334513a644e3e510ce70a93b2ba))

### Bug Fixes

- **connector:** [checkout] accept unknown card_type, card_category and issuer_country in payment responses ([#3111](https://github.com/juspay/connector-service/pull/3111)) ([`febbfb6`](https://github.com/juspay/connector-service/commit/febbfb6110db5bc951e139a0a1f5eeb104a3221e))

### Testing

- **e2e:** Add Fiserv Commerce Hub card coverage ([#3101](https://github.com/juspay/connector-service/pull/3101)) ([`67acd5f`](https://github.com/juspay/connector-service/commit/67acd5f217807c3f991b2dce4821a8a142588da2))

### Miscellaneous Tasks

- **deps:** Refresh build metadata dependencies ([#3109](https://github.com/juspay/connector-service/pull/3109)) ([`563856a`](https://github.com/juspay/connector-service/commit/563856ab0f1036dd00389e7c792a4a8ed6ec7842))

**Full Changelog:** [`2026.12.23.0...2026.12.24.0`](https://github.com/juspay/connector-service/compare/2026.12.23.0...2026.12.24.0)

- - -

## 2026.12.23.0

### Features

- **connector:** Add reddot preauthorization ([#3079](https://github.com/juspay/connector-service/pull/3079)) ([`a9541be`](https://github.com/juspay/connector-service/commit/a9541bed45596365b8215b4c5d5b61dc867fac3e))

### Bug Fixes

- **santander:**
  - Add source account and routing fields to TED payouts ([#3108](https://github.com/juspay/connector-service/pull/3108)) ([`452ec78`](https://github.com/juspay/connector-service/commit/452ec7819781ee583f64322ef3bf12e27359520c))
  - Avoid inferring payout failure from HTTP errors ([#3113](https://github.com/juspay/connector-service/pull/3113)) ([`dbcae36`](https://github.com/juspay/connector-service/commit/dbcae3696139f47836f58d1c2bc65a7061a66a4b))

### Testing

- **e2e:** Add Checkout card payment coverage ([#3083](https://github.com/juspay/connector-service/pull/3083)) ([`c2c1a42`](https://github.com/juspay/connector-service/commit/c2c1a42b38ea97d47a76ed3572b68b719d4b401c))

**Full Changelog:** [`2026.12.21.1...2026.12.23.0`](https://github.com/juspay/connector-service/compare/2026.12.21.1...2026.12.23.0)

- - -

## 2026.12.21.1

### Bug Fixes

- **connector:**
  - [Rapyd] Sign vault card authorizations after substitution ([#3061](https://github.com/juspay/connector-service/pull/3061)) ([`af4bb4e`](https://github.com/juspay/connector-service/commit/af4bb4e8258f800171a8611b3b04eeddcffd1621))
  - [AsiaPay] remove refund sync money checks ([#3099](https://github.com/juspay/connector-service/pull/3099)) ([`45edd19`](https://github.com/juspay/connector-service/commit/45edd197c9ef972555fb3ba1dc3947bb713df733))
- **tamara:** Locale support for tamara ([#3090](https://github.com/juspay/connector-service/pull/3090)) ([`5289f12`](https://github.com/juspay/connector-service/commit/5289f12bf37b43c432c6a0678cad493a87ed2776))

**Full Changelog:** [`2026.12.21.0...2026.12.21.1`](https://github.com/juspay/connector-service/compare/2026.12.21.0...2026.12.21.1)

- - -

## 2026.12.21.0

### Features

- **connector:** Add Pingpong integration ([#3067](https://github.com/juspay/connector-service/pull/3067)) ([`c8dd83d`](https://github.com/juspay/connector-service/commit/c8dd83d96856d4b4664301b6874465bed774535c))

**Full Changelog:** [`2026.12.20.0...2026.12.21.0`](https://github.com/juspay/connector-service/compare/2026.12.20.0...2026.12.21.0)

- - -

## 2026.12.20.0

### Features

- **connector:** [AsiaPay] add card and LINE Pay integration ([#2907](https://github.com/juspay/connector-service/pull/2907)) ([`b4f44e7`](https://github.com/juspay/connector-service/commit/b4f44e72b9a6b62e1ef862d776ccb31b6da5acd2))

### Bug Fixes

- Accept blank optional 3DS message versions ([#3096](https://github.com/juspay/connector-service/pull/3096)) ([`70c0130`](https://github.com/juspay/connector-service/commit/70c0130d86a3e0d7486da8e0c9c4964e787ea754))

**Full Changelog:** [`2026.12.19.0...2026.12.20.0`](https://github.com/juspay/connector-service/compare/2026.12.19.0...2026.12.20.0)

- - -

## 2026.12.19.0

### Features

- **connector:**
  - Adding GPAY for [TRAVELHUB] ([#2966](https://github.com/juspay/connector-service/pull/2966)) ([`50c1ef2`](https://github.com/juspay/connector-service/commit/50c1ef253ba526442e401008e811f8b01212b258))
  - [Elavon] handle Converge Export Script webhooks ([#3072](https://github.com/juspay/connector-service/pull/3072)) ([`1a2919d`](https://github.com/juspay/connector-service/commit/1a2919d807f4f3cb4b4b4628b0023fd86ec265bd))
  - [Rapyd] Sync payments by attempt reference ([#3085](https://github.com/juspay/connector-service/pull/3085)) ([`675d725`](https://github.com/juspay/connector-service/commit/675d725363315bdd18447bc2de75d83725f6baae))
  - [Eron] handle deposit notifications ([#3075](https://github.com/juspay/connector-service/pull/3075)) ([`684e512`](https://github.com/juspay/connector-service/commit/684e512995f17d8a599785646013ea436d1a311b))

### Bug Fixes

- **connector:**
  - [Ilixium] PSync keeps status when payment is not in history ([#3066](https://github.com/juspay/connector-service/pull/3066)) ([`f972ab6`](https://github.com/juspay/connector-service/commit/f972ab60066ebfafcbf8df30d48c22df25fb9515))
  - Adding DUITNOW PM for REVPAY ([#3089](https://github.com/juspay/connector-service/pull/3089)) ([`a617f0d`](https://github.com/juspay/connector-service/commit/a617f0dcb70ef1640d697286a327e7ff4687de93))
  - Forward 3DS for Rapyd Google Pay PAN_ONLY ([#3092](https://github.com/juspay/connector-service/pull/3092)) ([`4127437`](https://github.com/juspay/connector-service/commit/41274375c6561d5112c46172531f97e9b1c85bd7))
  - [Worldpayxml] read card type from the scheme code when cardBin is absent ([#3091](https://github.com/juspay/connector-service/pull/3091)) ([`5a0347d`](https://github.com/juspay/connector-service/commit/5a0347d04b13cde4e2ca6e45e625b6bf46a220dc))

**Full Changelog:** [`2026.12.16.1...2026.12.19.0`](https://github.com/juspay/connector-service/compare/2026.12.16.1...2026.12.19.0)

- - -

## 2026.12.16.1

### Features

- **connector:** Add worldpay raft stp terminal id & stp bank id field ([#3082](https://github.com/juspay/connector-service/pull/3082)) ([`f42f065`](https://github.com/juspay/connector-service/commit/f42f0658dbd2909d17b938c132d97c79baf44b02))

### Bug Fixes

- **connector:** Keep issuer data on Worldpay XML declines ([#3080](https://github.com/juspay/connector-service/pull/3080)) ([`923bcc6`](https://github.com/juspay/connector-service/commit/923bcc6c4f6754d6a72f6b7f2bd128db62c1b0e2))

**Full Changelog:** [`2026.12.16.0...2026.12.16.1`](https://github.com/juspay/connector-service/compare/2026.12.16.0...2026.12.16.1)

- - -

## 2026.12.16.0

### Features

- **connector:**
  - [Eron] support Chile bank transfer and stop writing raw payment_info into connector_metadata ([#3063](https://github.com/juspay/connector-service/pull/3063)) ([`b4bebb9`](https://github.com/juspay/connector-service/commit/b4bebb9319cbeb8f081c2793f5c1e47df8fe12bd))
  - Add Eron payout connector with tes bank transfer rail ([#3050](https://github.com/juspay/connector-service/pull/3050)) ([`85ee62d`](https://github.com/juspay/connector-service/commit/85ee62d94019d7d55b0a0986ddd5b7af729f7b91))

### Bug Fixes

- **vault:** [Proxy] formUrl vault proxy injector version bump changes ([#3076](https://github.com/juspay/connector-service/pull/3076)) ([`fe262d4`](https://github.com/juspay/connector-service/commit/fe262d4a5f149e31673e5bac9be800a6bfef444a))

**Full Changelog:** [`2026.12.15.1...2026.12.16.0`](https://github.com/juspay/connector-service/compare/2026.12.15.1...2026.12.16.0)

- - -

## 2026.12.15.1

### Features

- **payouts:** Add manual review status and webhook event ([#3074](https://github.com/juspay/connector-service/pull/3074)) ([`c6250cb`](https://github.com/juspay/connector-service/commit/c6250cb050d6956c5850660b6f488302d63dd8a2))

### Bug Fixes

- **connector:** [ADYEN] Add Expire Webhook Event ([#3073](https://github.com/juspay/connector-service/pull/3073)) ([`89ef47e`](https://github.com/juspay/connector-service/commit/89ef47e153e1438bbcd260856f91bd807b459973))

### Refactors

- **config:** Scope request overrides ([#3020](https://github.com/juspay/connector-service/pull/3020)) ([`6d65cb6`](https://github.com/juspay/connector-service/commit/6d65cb600b1c2a2367c31982f3e6bff495878945))

### Testing

- **e2e:** Expand shared card sandbox coverage ([#3077](https://github.com/juspay/connector-service/pull/3077)) ([`955b674`](https://github.com/juspay/connector-service/commit/955b67468be4b80be344edc114fa6864e096189a))

**Full Changelog:** [`2026.12.15.0...2026.12.15.1`](https://github.com/juspay/connector-service/compare/2026.12.15.0...2026.12.15.1)

- - -

## 2026.12.15.0

### Features

- **payment_methods:** Pay vault-held Apple Pay and Google Pay through the vault proxy ([#3032](https://github.com/juspay/connector-service/pull/3032)) ([`dc1ece0`](https://github.com/juspay/connector-service/commit/dc1ece0583bca622666e504797cd9223b1166f34))

### Bug Fixes

- **connector:** [Fiservcommercehub, Worldpayxml] fall back to billing name for cardholder name ([#3046](https://github.com/juspay/connector-service/pull/3046)) ([`67c6d6c`](https://github.com/juspay/connector-service/commit/67c6d6c161fb169187a4af2527a9d919a0574987))

**Full Changelog:** [`2026.12.14.1...2026.12.15.0`](https://github.com/juspay/connector-service/compare/2026.12.14.1...2026.12.15.0)

- - -

## 2026.12.14.1

### Bug Fixes

- Treat blank state ISO codes as None ([#3055](https://github.com/juspay/connector-service/pull/3055)) ([`d1772bb`](https://github.com/juspay/connector-service/commit/d1772bbda2574619c387bb28a0413bef689158d9))

**Full Changelog:** [`2026.12.14.0...2026.12.14.1`](https://github.com/juspay/connector-service/compare/2026.12.14.0...2026.12.14.1)

- - -

## 2026.12.14.0

### Features

- **connector:**
  - Add zero auth mandate with supported payment methods ([#3045](https://github.com/juspay/connector-service/pull/3045)) ([`2b2c6b1`](https://github.com/juspay/connector-service/commit/2b2c6b14098ae45765c205a1775cbc867aae8d23))
  - [Elavon] 3DS through Elavon's 3DS Server ([#2996](https://github.com/juspay/connector-service/pull/2996)) ([`c98f5dd`](https://github.com/juspay/connector-service/commit/c98f5dd452d6a68b41a5e858ffe7898c6402d164))
- **framework:** Add avs check flag in setupmandate request ([#3054](https://github.com/juspay/connector-service/pull/3054)) ([`28c741a`](https://github.com/juspay/connector-service/commit/28c741a430dc1c33f442d58f102d8e3322edc991))

### Bug Fixes

- **connector:**
  - [JPMorgan] extend 3DS pass-through and correct wallet MIT account types ([#3041](https://github.com/juspay/connector-service/pull/3041)) ([`9eca548`](https://github.com/juspay/connector-service/commit/9eca548d37416213da11c5c01c7c6cdb722f6811))
  - [PayPal] PSync must not fail when an order has no payer-action link ([#3036](https://github.com/juspay/connector-service/pull/3036)) ([`aa1b095`](https://github.com/juspay/connector-service/commit/aa1b095a7f22a5c14a2359c0553a54990bec0055))
  - [Elavon PG] acknowledge webhooks with 201 ([#2922](https://github.com/juspay/connector-service/pull/2922)) ([`65cad51`](https://github.com/juspay/connector-service/commit/65cad511dce0c0091251a37c12445583fb37b32e))
  - [Eron] sign status calls with the merchant API key and accept generic card redirect as WebPay ([#3005](https://github.com/juspay/connector-service/pull/3005)) ([`6fa597f`](https://github.com/juspay/connector-service/commit/6fa597f8d5c719b4586d30f6d1b4e603b539f144))

**Full Changelog:** [`2026.12.11.1...2026.12.14.0`](https://github.com/juspay/connector-service/compare/2026.12.11.1...2026.12.14.0)

- - -

## 2026.12.11.1

### Features

- **sdk:** Export dependency health client ([#3049](https://github.com/juspay/connector-service/pull/3049)) ([`a346f5b`](https://github.com/juspay/connector-service/commit/a346f5bff2e81c6ec55435f90554cec38c2d6ac3))

**Full Changelog:** [`2026.12.11.0...2026.12.11.1`](https://github.com/juspay/connector-service/compare/2026.12.11.0...2026.12.11.1)

- - -

## 2026.12.11.0

### Features

- **connector:** Add network token payment method for tesouro ([#3043](https://github.com/juspay/connector-service/pull/3043)) ([`50ff469`](https://github.com/juspay/connector-service/commit/50ff469ba158c9446583f893d7b303f42e165930))
- Add UCS dependency health checks ([#3039](https://github.com/juspay/connector-service/pull/3039)) ([`764d129`](https://github.com/juspay/connector-service/commit/764d129ff4bc953f576204c95e3e3bd3b9ccc754))

### Bug Fixes

- **tamara:** Webhook order expired declined events ([#3037](https://github.com/juspay/connector-service/pull/3037)) ([`e08f04e`](https://github.com/juspay/connector-service/commit/e08f04e43aea28d3d31faa9b20b3f1c8a2525e51))

**Full Changelog:** [`2026.12.10.1...2026.12.11.0`](https://github.com/juspay/connector-service/compare/2026.12.10.1...2026.12.11.0)

- - -

## 2026.12.10.1

### Bug Fixes

- **connector:** [REVPAY] passing country_code from card_info when billing addr not available ([#3042](https://github.com/juspay/connector-service/pull/3042)) ([`84daefa`](https://github.com/juspay/connector-service/commit/84daefa1eff30e4b943b426e1c22bfce43f7c434))

**Full Changelog:** [`2026.12.10.0...2026.12.10.1`](https://github.com/juspay/connector-service/compare/2026.12.10.0...2026.12.10.1)

- - -

## 2026.12.10.0

### Features

- **connector:** Tesouro connector enhancemnet ([#3027](https://github.com/juspay/connector-service/pull/3027)) ([`90784e7`](https://github.com/juspay/connector-service/commit/90784e7ba19104a73aa5e07c28d01e6ec3945eda))
- **vaultProxy:** [Proxy] Payload changes for supporting encryption flow for vault proxy ([#2991](https://github.com/juspay/connector-service/pull/2991)) ([`317f081`](https://github.com/juspay/connector-service/commit/317f081a05d7a61fdcdeed8379c7f6109f5e47b4))

### Bug Fixes

- **connectors:** Validate callback configuration for PayHere and Globalpay ([#3031](https://github.com/juspay/connector-service/pull/3031)) ([`3848e52`](https://github.com/juspay/connector-service/commit/3848e52aa5a1f7c684a9f89333912c305c4e82e1))

**Full Changelog:** [`2026.12.09.0...2026.12.10.0`](https://github.com/juspay/connector-service/compare/2026.12.09.0...2026.12.10.0)

- - -

## 2026.12.09.0

### Bug Fixes

- [TRAVELHUB] populating proper connector message in the resp ([#3024](https://github.com/juspay/connector-service/pull/3024)) ([`e95bc1a`](https://github.com/juspay/connector-service/commit/e95bc1a8fd06332c34edfac4a2e7606157aaae6a))

### Refactors

- **connector:** Split transformers into per-flow modules for 81 connectors ([#2994](https://github.com/juspay/connector-service/pull/2994)) ([`4c25790`](https://github.com/juspay/connector-service/commit/4c25790e7f198423a1267188bf61927cce51ac0c))

### Testing

- **e2e:** Expand Stripe card payment coverage ([#3021](https://github.com/juspay/connector-service/pull/3021)) ([`ce62c64`](https://github.com/juspay/connector-service/commit/ce62c64a212e83796c2e24c6eceb32525f6e8a90))

**Full Changelog:** [`2026.12.08.0...2026.12.09.0`](https://github.com/juspay/connector-service/compare/2026.12.08.0...2026.12.09.0)

- - -

## 2026.12.08.0

### Features

- **connector:**
  - Add Worldpay Raft pass through 3ds flow ([#3014](https://github.com/juspay/connector-service/pull/3014)) ([`27af59c`](https://github.com/juspay/connector-service/commit/27af59c4f44e77d57c3a47b4245bcb2cb9ec553c))
  - [Mifinity] Add MiFinity Pay by Bank via Open Banking redirect ([#3009](https://github.com/juspay/connector-service/pull/3009)) ([`26330f4`](https://github.com/juspay/connector-service/commit/26330f43266650162a8bf7165d8d4dff070e9eb7))
  - Add payment method id for moneris authorize ([#3013](https://github.com/juspay/connector-service/pull/3013)) ([`70c3eb7`](https://github.com/juspay/connector-service/commit/70c3eb7a41264676385b211e1ed80496133de9d1))
  - [Ipay] add network token plus cryptogram payments ([#2965](https://github.com/juspay/connector-service/pull/2965)) ([`c96b670`](https://github.com/juspay/connector-service/commit/c96b67042b8167fd1ca431d0fd2400a35e25b11b))

### Bug Fixes

- **connector:**
  - [JPMorgan] Fix error handling ([#3016](https://github.com/juspay/connector-service/pull/3016)) ([`3746faf`](https://github.com/juspay/connector-service/commit/3746faf80c45bf4d758703c618504edb6ae4c5c8))
  - Handle 2 digit eci value for worldpay raft ([#3017](https://github.com/juspay/connector-service/pull/3017)) ([`0206da0`](https://github.com/juspay/connector-service/commit/0206da09a1d554331526e86ac313bde1541cd4f1))
  - Remove trailing slash from Cryptopay production URLs ([#3022](https://github.com/juspay/connector-service/pull/3022)) ([`88779a1`](https://github.com/juspay/connector-service/commit/88779a10d6e8a0febd263b8e93f4c1d0cf5e91f0))

### Testing

- **e2e:** Add connector-focused Playwright UI ([#2970](https://github.com/juspay/connector-service/pull/2970)) ([`14c5354`](https://github.com/juspay/connector-service/commit/14c535403961ec3cfca88760c46e41c7f3116fbf))

**Full Changelog:** [`2026.12.07.1...2026.12.08.0`](https://github.com/juspay/connector-service/compare/2026.12.07.1...2026.12.08.0)

- - -

## 2026.12.07.1

### Features

- **connector:**
  - [TRAVELHUB] zero dollar auth support ([#3000](https://github.com/juspay/connector-service/pull/3000)) ([`68c148c`](https://github.com/juspay/connector-service/commit/68c148c55683b4451250b893ae1ee6590051d8a0))
  - [Multisafepay] Add cards and googlepay support ([#2980](https://github.com/juspay/connector-service/pull/2980)) ([`0762fd4`](https://github.com/juspay/connector-service/commit/0762fd4a166432a3ce7fa787d6b982ce8333c77c))

**Full Changelog:** [`2026.12.07.0...2026.12.07.1`](https://github.com/juspay/connector-service/compare/2026.12.07.0...2026.12.07.1)

- - -

## 2026.12.07.0

### Features

- **connector:**
  - [Zift] add billing email to payment requests ([#2999](https://github.com/juspay/connector-service/pull/2999)) ([`a8fef06`](https://github.com/juspay/connector-service/commit/a8fef06710369021cdb275e69470479a5387749b))
  - [Kount] exclude_device flag for device-less MOTO orders ([#2964](https://github.com/juspay/connector-service/pull/2964)) ([`df74cdf`](https://github.com/juspay/connector-service/commit/df74cdf281f98acdbf4c1e3111443745fc74baf8))
  - Add proxy mit flow for worldpay raft apple pay & google pay ([#3008](https://github.com/juspay/connector-service/pull/3008)) ([`8dd72ed`](https://github.com/juspay/connector-service/commit/8dd72ed7ed348b9b85460619d5ea8df73b0e9c0b))

**Full Changelog:** [`2026.12.04.0...2026.12.07.0`](https://github.com/juspay/connector-service/compare/2026.12.04.0...2026.12.07.0)

- - -

## 2026.12.04.0

### Features

- **connector:** [Datatrans] Implement Payment and Refund Webhooks ([#2967](https://github.com/juspay/connector-service/pull/2967)) ([`29fb479`](https://github.com/juspay/connector-service/commit/29fb479416d621960dd569ec04b62703212f9559))

### Bug Fixes

- **connector:** [REVPAY] accept Payment_ID and Key_Index as either JSON numbers or numeric strings ([#2995](https://github.com/juspay/connector-service/pull/2995)) ([`eed97c4`](https://github.com/juspay/connector-service/commit/eed97c45828072ac3d3f3bc675894cd6cd136e6d))

**Full Changelog:** [`2026.12.03.1...2026.12.04.0`](https://github.com/juspay/connector-service/compare/2026.12.03.1...2026.12.04.0)

- - -

## 2026.12.03.1

### Features

- **connector:** [Datatrans] enhance wallet payment flows ([#2979](https://github.com/juspay/connector-service/pull/2979)) ([`8b84e64`](https://github.com/juspay/connector-service/commit/8b84e641ac9167d02ea2f6a3b719f07a153d88aa))

### Bug Fixes

- **connector:** [Paypal] tolerate malformed network_transaction_reference and recover authorize_id in psync ([#3001](https://github.com/juspay/connector-service/pull/3001)) ([`d592ec2`](https://github.com/juspay/connector-service/commit/d592ec206ad961d3c1de29d95a2b8b076af3742d))
- **kgp:** Process payment and refund webhooks ([#2998](https://github.com/juspay/connector-service/pull/2998)) ([`79596ce`](https://github.com/juspay/connector-service/commit/79596ceaddf50801ef7323e2e9790580c3e9d36f))

**Full Changelog:** [`2026.12.03.0...2026.12.03.1`](https://github.com/juspay/connector-service/compare/2026.12.03.0...2026.12.03.1)

- - -

## 2026.12.03.0

### Features

- **connector:**
  - Add RAFT PSync flow to recover payment status after timeouts ([#2910](https://github.com/juspay/connector-service/pull/2910)) ([`c9d6707`](https://github.com/juspay/connector-service/commit/c9d670739cf9a7d14f6c4eae4a3d069aaba8c7b1))
  - [Fire] add Fire open banking connector ([#2954](https://github.com/juspay/connector-service/pull/2954)) ([`38d38e0`](https://github.com/juspay/connector-service/commit/38d38e0b6350eedf0bae6fd26b0ce95007fcca6f))
  - [Paysafe] Add Paysafe Payout Flow ([#2349](https://github.com/juspay/connector-service/pull/2349)) ([`0f15f5f`](https://github.com/juspay/connector-service/commit/0f15f5fbceb8eeb4b9caa59ab705c5aa01a84f85))

### Bug Fixes

- **cards:** Support 19-digit PANs in network detection ([#2951](https://github.com/juspay/connector-service/pull/2951)) ([`0c99e1d`](https://github.com/juspay/connector-service/commit/0c99e1d3ed4155928fa4a82ae8788efb6b9813ad))
- **payhere:** Reject empty merchant_secret ([#2997](https://github.com/juspay/connector-service/pull/2997)) ([`cef82df`](https://github.com/juspay/connector-service/commit/cef82dfbd0adbb5f39dea4047c32af87fbb7f61c))
- **webhooks:** Accept Worldpay authorisation without context ([#2990](https://github.com/juspay/connector-service/pull/2990)) ([`43f6127`](https://github.com/juspay/connector-service/commit/43f612748c260f850fcbcd0001a8eac21fb9dc7b))

**Full Changelog:** [`2026.12.02.1...2026.12.03.0`](https://github.com/juspay/connector-service/compare/2026.12.02.1...2026.12.03.0)

- - -

## 2026.12.02.1

### Features

- **connector:** [JPMorgan] Populate avs and cvv result in payment response ([#2984](https://github.com/juspay/connector-service/pull/2984)) ([`60c5a6e`](https://github.com/juspay/connector-service/commit/60c5a6ecf1a6cf9dc2bdab82c0b977d44dd594a3))
- **events:** Distinguish webhook parse and handle flows ([#2987](https://github.com/juspay/connector-service/pull/2987)) ([`077cef2`](https://github.com/juspay/connector-service/commit/077cef2896bcf6ea638ca68bff071ecb94c1d0de))

### Bug Fixes

- **ci:** Updated s3 path with latest stripe creds ([#2993](https://github.com/juspay/connector-service/pull/2993)) ([`9445c5b`](https://github.com/juspay/connector-service/commit/9445c5b438db7dc8045f5cd45c1c18122f63d11b))
- **connector:** Raft response parsing for user data field ([#2986](https://github.com/juspay/connector-service/pull/2986)) ([`8da6e7b`](https://github.com/juspay/connector-service/commit/8da6e7b63df6439d4266960ae562fb5d0af8516e))

### Refactors

- **cards:** Make card types standalone ([#2988](https://github.com/juspay/connector-service/pull/2988)) ([`2b2ebb6`](https://github.com/juspay/connector-service/commit/2b2ebb69fc4d84bd74bbbfcc52e8a2f4fb63cb09))

**Full Changelog:** [`2026.12.02.0...2026.12.02.1`](https://github.com/juspay/connector-service/compare/2026.12.02.0...2026.12.02.1)

- - -

## 2026.12.02.0

### Features

- **connector:**
  - [Elavon] add Google Pay with Converge decryption ([#2972](https://github.com/juspay/connector-service/pull/2972)) ([`3e70e48`](https://github.com/juspay/connector-service/commit/3e70e48691904f3d17f475a43c0ac9c0eddf3af1))
  - [PLAID] add PaymentMethodService.GetAccountDetails flow and include it in composite payment method get ([#2946](https://github.com/juspay/connector-service/pull/2946)) ([`4856c82`](https://github.com/juspay/connector-service/commit/4856c8299ef956c11363a47a09d15a217e6c9853))

### Bug Fixes

- **connector:** Match Nuvei refund webhooks to payments and refunds ([#2985](https://github.com/juspay/connector-service/pull/2985)) ([`e7214c7`](https://github.com/juspay/connector-service/commit/e7214c79dc66677eb7a74e366234f4824e6839fd))

**Full Changelog:** [`2026.12.01.2...2026.12.02.0`](https://github.com/juspay/connector-service/compare/2026.12.01.2...2026.12.02.0)

- - -

## 2026.12.01.2

### Features

- **connector:**
  - Add fiservcommercehub 3ds flow ([#2944](https://github.com/juspay/connector-service/pull/2944)) ([`44855ee`](https://github.com/juspay/connector-service/commit/44855ee5153843d013b0cccf3dd2f0b6d668131e))
  - [KGP] add Omise-backed KGP connector ([#2648](https://github.com/juspay/connector-service/pull/2648)) ([`ecb88dc`](https://github.com/juspay/connector-service/commit/ecb88dc4c8b7224635ddb2329aa46a59bf8e200b))

### Bug Fixes

- **connector:** [Rapyd] Omit customer interaction fields from MITs ([#2982](https://github.com/juspay/connector-service/pull/2982)) ([`755ee92`](https://github.com/juspay/connector-service/commit/755ee92cf53f502860106daef6e967593e54dccb))
- **paco:** Map approval code to auth code ([#2521](https://github.com/juspay/connector-service/pull/2521)) ([`d186410`](https://github.com/juspay/connector-service/commit/d18641076a2f7fb3eadbd76a700f2c2aed4cb458))

**Full Changelog:** [`2026.12.01.1...2026.12.01.2`](https://github.com/juspay/connector-service/compare/2026.12.01.1...2026.12.01.2)

- - -

## 2026.12.01.1

### Miscellaneous Tasks

- **deps:** Dep bumps on main ([#2981](https://github.com/juspay/connector-service/pull/2981)) ([`010fb30`](https://github.com/juspay/connector-service/commit/010fb302e3a4a244a0ff723a0e681d3e9e1c39bb))

**Full Changelog:** [`2026.12.01.0...2026.12.01.1`](https://github.com/juspay/connector-service/compare/2026.12.01.0...2026.12.01.1)

- - -

## 2026.12.01.0

### Features

- **connector:** [PayPal] decrypted Google Pay verification, assurance details and 3DS completion ([#2960](https://github.com/juspay/connector-service/pull/2960)) ([`0becd59`](https://github.com/juspay/connector-service/commit/0becd5908e8b7b01de05ae3a6c600091d020b44b))
- **proto:** Typed 3DS authenticate contract for external authentication (Netcetera) ([#2267](https://github.com/juspay/connector-service/pull/2267)) ([`94684bc`](https://github.com/juspay/connector-service/commit/94684bc6d80a3b5fd77d3d04c7686538256069b7))

**Full Changelog:** [`2026.11.30.1...2026.12.01.0`](https://github.com/juspay/connector-service/compare/2026.11.30.1...2026.12.01.0)

- - -

## 2026.11.30.1

### Features

- **connector:**
  - [Rapyd] Use customers for SetupMandate ([#2958](https://github.com/juspay/connector-service/pull/2958)) ([`09cc0fa`](https://github.com/juspay/connector-service/commit/09cc0faa1c128074fb79e497fa511cc07b98d614))
  - [GoTyme] Propagate connector account identifiers for GoTyme payout transfer and sync flow ([#2942](https://github.com/juspay/connector-service/pull/2942)) ([`80a1d77`](https://github.com/juspay/connector-service/commit/80a1d7727677b91f5b212e3616a5492fcfe7d4be))

### Bug Fixes

- **connector:**
  - [PayNearMe] Send numeric partial refund amounts ([#2959](https://github.com/juspay/connector-service/pull/2959)) ([`e74947f`](https://github.com/juspay/connector-service/commit/e74947f568af9605fd5608546323a6c09962c673))
  - [Jpmorgan, TsysTransit, Stripe, Ilixium, Checkout] ([#2963](https://github.com/juspay/connector-service/pull/2963)) ([`a11cf6b`](https://github.com/juspay/connector-service/commit/a11cf6b4c3945c8b11d35f583db33850ee476783))
  - Block moneris setup mandate request with non zero amount ([#2971](https://github.com/juspay/connector-service/pull/2971)) ([`2bbf6a7`](https://github.com/juspay/connector-service/commit/2bbf6a72e7a6625dcaf1aa768e82d82f82a7a327))
- [TRAVELHUB] Adding authentication support ([#2973](https://github.com/juspay/connector-service/pull/2973)) ([`4615c78`](https://github.com/juspay/connector-service/commit/4615c784b5105356b70d84a9043577dfdaa6c2e8))

### Testing

- **e2e:** Cover core Adyen payment lifecycles ([#2759](https://github.com/juspay/connector-service/pull/2759)) ([`7cc069f`](https://github.com/juspay/connector-service/commit/7cc069fbca0a2b5eb0b29ab3a2d980c820344471))

### Miscellaneous Tasks

- **grace:** Align GRACE with the current connector contract, certification and 3DS return flow ([#2968](https://github.com/juspay/connector-service/pull/2968)) ([`3e46559`](https://github.com/juspay/connector-service/commit/3e46559bc263eadd85e6c6aad3211f0ac399144d))

**Full Changelog:** [`2026.11.30.0...2026.11.30.1`](https://github.com/juspay/connector-service/compare/2026.11.30.0...2026.11.30.1)

- - -

## 2026.11.30.0

### Features

- **connector:** [FiservCommerceHub] add webhook event parsing ([#2948](https://github.com/juspay/connector-service/pull/2948)) ([`8b2d98d`](https://github.com/juspay/connector-service/commit/8b2d98d9c0aff58b4af0b06e9fcf684a5bf35d7b))

### Bug Fixes

- **connector:** [clearsale_br] deserialization fix ([#2956](https://github.com/juspay/connector-service/pull/2956)) ([`a2d27e5`](https://github.com/juspay/connector-service/commit/a2d27e5623121cce0d448fd5860f692e1dbba4bf))

**Full Changelog:** [`2026.11.27.1...2026.11.30.0`](https://github.com/juspay/connector-service/compare/2026.11.27.1...2026.11.30.0)

- - -

## 2026.11.27.1

### Features

- **connector:**
  - Support Fiserv Commerce Hub MITs with card and network tokens ([#2947](https://github.com/juspay/connector-service/pull/2947)) ([`4cee3ba`](https://github.com/juspay/connector-service/commit/4cee3bae2c5b68136f5f683174b087eac6f8c86c))
  - [Stripe] add Klarna mandate support for normal and connect payments ([#2918](https://github.com/juspay/connector-service/pull/2918)) ([`984d7f2`](https://github.com/juspay/connector-service/commit/984d7f200fe284bda2a9556714b7a646d90b0a01))
- **flywire:** Re-enable checkout payment methods ([#2955](https://github.com/juspay/connector-service/pull/2955)) ([`101c454`](https://github.com/juspay/connector-service/commit/101c45400ebe09e206f5b79a9ea69fb421ad14b0))

**Full Changelog:** [`2026.11.27.0...2026.11.27.1`](https://github.com/juspay/connector-service/compare/2026.11.27.0...2026.11.27.1)

- - -

## 2026.11.27.0

### Bug Fixes

- **connector:** [Rapyd] Omit absent optional request fields ([#2952](https://github.com/juspay/connector-service/pull/2952)) ([`bc55174`](https://github.com/juspay/connector-service/commit/bc551749517d26a3941d2bd4082cba857cb340f0))

### Miscellaneous Tasks

- **connector:** Silverflow, paypal, authorizedotnet, truelayer, trustly, checkout, nuvei, authipay, cybersource ([#2953](https://github.com/juspay/connector-service/pull/2953)) ([`b4ed765`](https://github.com/juspay/connector-service/commit/b4ed765c03699024311b3fa62d50ed2f94bfebc1))

**Full Changelog:** [`2026.11.26.0...2026.11.27.0`](https://github.com/juspay/connector-service/compare/2026.11.26.0...2026.11.27.0)

- - -

## 2026.11.26.0

### Features

- **connector:** [Rapyd] map per-payment AVS checks ([#2939](https://github.com/juspay/connector-service/pull/2939)) ([`b3b2fcc`](https://github.com/juspay/connector-service/commit/b3b2fccfec2f5b64212ec90b21b7bc422a1d7ad4))

### Bug Fixes

- **connector:** [PayPal] send Mastercard NTI date on MITs and use a distinct request id per partial capture ([#2949](https://github.com/juspay/connector-service/pull/2949)) ([`681713b`](https://github.com/juspay/connector-service/commit/681713bc39a8096159648d7e2b1287e755c485da))
- **flywire:** Separate checkout session and payment IDs ([#2938](https://github.com/juspay/connector-service/pull/2938)) ([`a5c628f`](https://github.com/juspay/connector-service/commit/a5c628f7951d3d5deafd44b639bcebaf64e19e19))

**Full Changelog:** [`2026.11.25.1...2026.11.26.0`](https://github.com/juspay/connector-service/compare/2026.11.25.1...2026.11.26.0)

- - -

## 2026.11.25.1

### Features

- **connector:** Add moneris zero auth mandate flow ([#2934](https://github.com/juspay/connector-service/pull/2934)) ([`493ff3c`](https://github.com/juspay/connector-service/commit/493ff3c406175ca74534857f32c9d91ca4fd965a))

### Bug Fixes

- **nuvei:** Improve billing and airline request mapping ([#2932](https://github.com/juspay/connector-service/pull/2932)) ([`701b606`](https://github.com/juspay/connector-service/commit/701b606d815832f60fbd2e764befda72d7fc29b6))

**Full Changelog:** [`2026.11.25.0...2026.11.25.1`](https://github.com/juspay/connector-service/compare/2026.11.25.0...2026.11.25.1)

- - -

## 2026.11.25.0

### Features

- **connector:**
  - [PayPal] NTI and network-token MITs, stored-credential CIT, multi-capture, incremental auth, zero-amount wallet setup ([#2754](https://github.com/juspay/connector-service/pull/2754)) ([`e1849bd`](https://github.com/juspay/connector-service/commit/e1849bd99f84107813d65a863adae7e8f150a318))
  - [JPMorgan] support SCA exemptions for MIT payments ([#2836](https://github.com/juspay/connector-service/pull/2836)) ([`82f62e9`](https://github.com/juspay/connector-service/commit/82f62e9fdf9351994abd3b2c3f4589794ca83bbf))

**Full Changelog:** [`2026.11.24.2...2026.11.25.0`](https://github.com/juspay/connector-service/compare/2026.11.24.2...2026.11.25.0)

- - -

## 2026.11.24.2

### Bug Fixes

- **connector:**
  - [Citigate] send US Telephone without requiring phone country code ([#2940](https://github.com/juspay/connector-service/pull/2940)) ([`0243caf`](https://github.com/juspay/connector-service/commit/0243caf9a830ff25c13a7df4122f667a02f09f36))
  - [Rapyd] forward per-payment descriptor and wallet ([#2905](https://github.com/juspay/connector-service/pull/2905)) ([`c19d057`](https://github.com/juspay/connector-service/commit/c19d057f8a56a97bdee69d89b4511bcbefba2a0b))
- **maya:** Mask secret authorization header ([#2815](https://github.com/juspay/connector-service/pull/2815)) ([`6c59b82`](https://github.com/juspay/connector-service/commit/6c59b8241885c9a85cf1e67d56b79a94a58bf13a))
- **qwikcilver:** Validate cancel redeem amount ([#2816](https://github.com/juspay/connector-service/pull/2816)) ([`8e3e5c7`](https://github.com/juspay/connector-service/commit/8e3e5c79741f282067bc1d25727eff75bb0dae6f))

### Miscellaneous Tasks

- **connector:** Tamara ([#2783](https://github.com/juspay/connector-service/pull/2783)) ([`d0abcfd`](https://github.com/juspay/connector-service/commit/d0abcfd39f85b2dc160b6245f69f4b6f976314fd))

**Full Changelog:** [`2026.11.24.1...2026.11.24.2`](https://github.com/juspay/connector-service/compare/2026.11.24.1...2026.11.24.2)

- - -

## 2026.11.24.1

### Bug Fixes

- **connector:** [checkout] correct async operation statuses and void webhook references ([#2937](https://github.com/juspay/connector-service/pull/2937)) ([`f738926`](https://github.com/juspay/connector-service/commit/f7389264868baef5f33ec2ccec82a3598db11e54))

**Full Changelog:** [`2026.11.24.0...2026.11.24.1`](https://github.com/juspay/connector-service/compare/2026.11.24.0...2026.11.24.1)

- - -

## 2026.11.24.0

### Features

- **connector:**
  - [Elavon] saved cards, void, reversal, $0 setup, incremental auth and external 3DS for Converge ([#2749](https://github.com/juspay/connector-service/pull/2749)) ([`f240cd0`](https://github.com/juspay/connector-service/commit/f240cd0cb0c291980482a11367f01aff724f8c6d))
  - Add moneris void post capture flow ([#2930](https://github.com/juspay/connector-service/pull/2930)) ([`97ee8d5`](https://github.com/juspay/connector-service/commit/97ee8d55e1eaa9da81d80010976aa094251b9bb7))

### Bug Fixes

- **connector:**
  - [Worldpayxml] use request reference fallback for sync ([#2917](https://github.com/juspay/connector-service/pull/2917)) ([`7de4ef3`](https://github.com/juspay/connector-service/commit/7de4ef30b6546f2b6f46e1f05d5620de15a3b7d1))
  - [Boost] sign the exact refund request body ([#2919](https://github.com/juspay/connector-service/pull/2919)) ([`5b809ea`](https://github.com/juspay/connector-service/commit/5b809ea04d65d51ee0b77e80da5d6f0b8f5145ef))
  - [Boost] reject unsigned webhook payment outcomes ([#2921](https://github.com/juspay/connector-service/pull/2921)) ([`4a914fb`](https://github.com/juspay/connector-service/commit/4a914fb00a418ad04cd225d60469e3d67827891b))
  - [Boost] report captured money only for charged webhooks ([#2920](https://github.com/juspay/connector-service/pull/2920)) ([`a4d829b`](https://github.com/juspay/connector-service/commit/a4d829b5186f23479e9600e234835297b310d478))

**Full Changelog:** [`2026.11.23.0...2026.11.24.0`](https://github.com/juspay/connector-service/compare/2026.11.23.0...2026.11.24.0)

- - -

## 2026.11.23.0

### Bug Fixes

- **connector:** [Adyen] combine outcome, reference, webhook, ECI, RepeatPayment and alignment fixes ([#2904](https://github.com/juspay/connector-service/pull/2904)) ([`6e74579`](https://github.com/juspay/connector-service/commit/6e7457974c5081598dba33eb6cdbc81a1f33b367))

### Testing

- **framework:** Add minimal Lean spec for authorize status ([#2916](https://github.com/juspay/connector-service/pull/2916)) ([`68392ac`](https://github.com/juspay/connector-service/commit/68392aca20a81dc14d3c4843d7437e9a9a042b68))

**Full Changelog:** [`2026.11.21.0...2026.11.23.0`](https://github.com/juspay/connector-service/compare/2026.11.21.0...2026.11.23.0)

- - -

## 2026.11.21.0

### Features

- **connector:** Worldpay Raft additional user data fields ([#2902](https://github.com/juspay/connector-service/pull/2902)) ([`b270870`](https://github.com/juspay/connector-service/commit/b270870b101282608871af3ae1918d7712ce57a8))

### Bug Fixes

- Combine status, secret, webhook, validation and tooling fixes ([#2903](https://github.com/juspay/connector-service/pull/2903)) ([`e18021e`](https://github.com/juspay/connector-service/commit/e18021e38f4f626c795d17a665bc03528c64dc78))
- Resolved merchanntTxnId sync ([#2908](https://github.com/juspay/connector-service/pull/2908)) ([`36d0579`](https://github.com/juspay/connector-service/commit/36d05793c428b09b3611f274d9717be4e6908643))

**Full Changelog:** [`2026.11.20.2...2026.11.21.0`](https://github.com/juspay/connector-service/compare/2026.11.20.2...2026.11.21.0)

- - -

## 2026.11.20.2

### Features

- **connector:** [Elavon PG] add incoming webhooks and Google Pay PAN_ONLY 3DS ([#2758](https://github.com/juspay/connector-service/pull/2758)) ([`51a911b`](https://github.com/juspay/connector-service/commit/51a911bc444f72389974482a0ad139305a0aca83))

### Bug Fixes

- **connector:** [ClearSale] accept product id as string and map Authe… ([#2895](https://github.com/juspay/connector-service/pull/2895)) ([`1d5f603`](https://github.com/juspay/connector-service/commit/1d5f6039aad649ce9c70e30b14196e7e64efc48b))
- **ffi:** Select sandbox connector configuration ([#2828](https://github.com/juspay/connector-service/pull/2828)) ([`d5bcf29`](https://github.com/juspay/connector-service/commit/d5bcf29ce3225ca80574393601b865fe34c7b369))

**Full Changelog:** [`2026.11.20.1...2026.11.20.2`](https://github.com/juspay/connector-service/compare/2026.11.20.1...2026.11.20.2)

- - -

## 2026.11.20.1

### Features

- **connector:** Worldpay Raft COF fix for amex and mastercard. ([#2900](https://github.com/juspay/connector-service/pull/2900)) ([`e359fe4`](https://github.com/juspay/connector-service/commit/e359fe45ea28ec393a27411c748ab4490e0a8ede))

### Bug Fixes

- **checkout:** Avoid indexed JSON writes in webhook tests ([#2896](https://github.com/juspay/connector-service/pull/2896)) ([`c0662ac`](https://github.com/juspay/connector-service/commit/c0662ac3d57bea49dfce155a61a0c8e145dd4b67))
- **connector:** [Revolv3] Make device manufacturer ID optional ([#2865](https://github.com/juspay/connector-service/pull/2865)) ([`5c7daf8`](https://github.com/juspay/connector-service/commit/5c7daf8a05a0bb812e09787fc64a43fb259db01b))
- **logging:** Restore overrides and add regression coverage ([#2776](https://github.com/juspay/connector-service/pull/2776)) ([`7be4b5d`](https://github.com/juspay/connector-service/commit/7be4b5dd81c842cf85564125cb0fdd181631d69e))

**Full Changelog:** [`2026.11.20.0...2026.11.20.1`](https://github.com/juspay/connector-service/compare/2026.11.20.0...2026.11.20.1)

- - -

## 2026.11.20.0

### Features

- **connector:**
  - [Worldpayvantiv] add MIT repeat payments and align response mappings ([#2761](https://github.com/juspay/connector-service/pull/2761)) ([`a5d7160`](https://github.com/juspay/connector-service/commit/a5d71604ac82ada8cd92bdac5e524a4f880036db))
  - [Checkout] support card payout webhooks ([#2766](https://github.com/juspay/connector-service/pull/2766)) ([`b7668e9`](https://github.com/juspay/connector-service/commit/b7668e93ae09a521afce956a4014902b440a05b6))

### Bug Fixes

- **connector:** [Rapyd] preserve stored-card purpose ([#2762](https://github.com/juspay/connector-service/pull/2762)) ([`4a91683`](https://github.com/juspay/connector-service/commit/4a91683186af23affd81eb840a657a237659a6ee))

**Full Changelog:** [`2026.11.18.2...2026.11.20.0`](https://github.com/juspay/connector-service/compare/2026.11.18.2...2026.11.20.0)

- - -

## 2026.11.18.2

### Features

- **connector:** Revpay Addition ([#2593](https://github.com/juspay/connector-service/pull/2593)) ([`69645b9`](https://github.com/juspay/connector-service/commit/69645b9ec3b79d7c205a360e59ba4fc3904f2b64))

### Bug Fixes

- **connector:** [TwoCTwoP_PACO] use priorPaymentResponseDetails in PSync/RSync inquiry responses ([#2765](https://github.com/juspay/connector-service/pull/2765)) ([`7f35e6e`](https://github.com/juspay/connector-service/commit/7f35e6e0b6293bca41775bd6e71ac4aca18bcb51))
- **webhooks:** Reverts Preserve Worldpay attempt context ([#2764](https://github.com/juspay/connector-service/pull/2764)) ([`403df70`](https://github.com/juspay/connector-service/commit/403df7094a5a9b4aa6c59d2511241ed4e0f94d4e))

### Revert

- **flywire:** Restore cards-only checkout sessions ([#2763](https://github.com/juspay/connector-service/pull/2763)) ([`60b4a66`](https://github.com/juspay/connector-service/commit/60b4a663942ec75c42584ff3808a248e9fd4d5ca))

**Full Changelog:** [`2026.11.18.1...2026.11.18.2`](https://github.com/juspay/connector-service/compare/2026.11.18.1...2026.11.18.2)

- - -

## 2026.11.18.1

### Features

- **framework:** Add typed sender_details for AFT in checkout and worldpayXML ([#2590](https://github.com/juspay/connector-service/pull/2590)) ([`b211435`](https://github.com/juspay/connector-service/commit/b21143579f18d282856c486d7dd72ec83b3b79c0))

### Bug Fixes

- **connector:** [ClearSale] add Superposition environment routing and lenient metadata decoding ([#2760](https://github.com/juspay/connector-service/pull/2760)) ([`74286d7`](https://github.com/juspay/connector-service/commit/74286d720e1d99ceb5959ad7b05a397d3a1513ed))

**Full Changelog:** [`2026.11.18.0...2026.11.18.1`](https://github.com/juspay/connector-service/compare/2026.11.18.0...2026.11.18.1)

- - -

## 2026.11.18.0

### Features

- **nuvei:** Map airline journeys and format travel dates ([#2699](https://github.com/juspay/connector-service/pull/2699)) ([`5cea535`](https://github.com/juspay/connector-service/commit/5cea5359df1f8486bf6292eb7d6aaf108a5ba16d))

### Bug Fixes

- **vault:** [Proxy] xml vault proxy version bump changes ([#2751](https://github.com/juspay/connector-service/pull/2751)) ([`8d8309c`](https://github.com/juspay/connector-service/commit/8d8309cea3f6bb2a60924b00d0eb2fb37e7fac03))

**Full Changelog:** [`2026.11.17.1...2026.11.18.0`](https://github.com/juspay/connector-service/compare/2026.11.17.1...2026.11.18.0)

- - -

## 2026.11.17.1

### Features

- **payouts:** Add Checkout Google Pay and purpose support ([#2753](https://github.com/juspay/connector-service/pull/2753)) ([`4a3a59b`](https://github.com/juspay/connector-service/commit/4a3a59bca18f4691e81953f40deee6a4e51f3145))

**Full Changelog:** [`2026.11.17.0...2026.11.17.1`](https://github.com/juspay/connector-service/compare/2026.11.17.0...2026.11.17.1)

- - -

## 2026.11.17.0

### Features

- **connector:** [NMI] send billing descriptor ([#2741](https://github.com/juspay/connector-service/pull/2741)) ([`1d22795`](https://github.com/juspay/connector-service/commit/1d22795e1278437f57c29b37da8dd600e2c30598))

**Full Changelog:** [`2026.11.16.4...2026.11.17.0`](https://github.com/juspay/connector-service/compare/2026.11.16.4...2026.11.17.0)

- - -


## 2026.11.16.3

### Bug Fixes

- **core:** Move runtime image to distroless debian13 and drop curl/li… ([#2757](https://github.com/juspay/connector-service/pull/2757)) ([`ca0fc8b`](https://github.com/juspay/connector-service/commit/ca0fc8bcb9d2463230ea3c0fbe47c74b0b7d5845))

**Full Changelog:** [`2026.11.16.2...2026.11.16.3`](https://github.com/juspay/connector-service/compare/2026.11.16.2...2026.11.16.3)

- - -

## 2026.11.16.2

### Features

- **connector:**
  - Add Payhound crypto connector (Authorize, PSync, Incoming Webhooks) ([#2173](https://github.com/juspay/connector-service/pull/2173)) ([`683a939`](https://github.com/juspay/connector-service/commit/683a9393b5a7613c5d4e09f0ed668d5deb16c1d2))
  - Add commerce hub applepay setupmandate flow ([#2756](https://github.com/juspay/connector-service/pull/2756)) ([`18197a8`](https://github.com/juspay/connector-service/commit/18197a888e4ee4187334261c81deaf840c4b544e))

### Bug Fixes

- **connector:**
  - [Stripe] pass billing zip and country in tokenization request- ([#2750](https://github.com/juspay/connector-service/pull/2750)) ([`fb878c9`](https://github.com/juspay/connector-service/commit/fb878c9512527e86377c1b9f20b62dadf73800df))
  - [Rapyd] forward client details and billing data ([#2747](https://github.com/juspay/connector-service/pull/2747)) ([`9bd2651`](https://github.com/juspay/connector-service/commit/9bd265181a04f7f33b88859030e347dbd6a2acd7))
- **webhooks:** Preserve Worldpay attempt context ([#2745](https://github.com/juspay/connector-service/pull/2745)) ([`a73f81d`](https://github.com/juspay/connector-service/commit/a73f81d69705aa04d900e4c8d87c6618c697226a))
- Harden verification and error handling ([#2746](https://github.com/juspay/connector-service/pull/2746)) ([`5b8b70b`](https://github.com/juspay/connector-service/commit/5b8b70b67b6dd324ec347812d63160f0a3e04d5d))

### Refactors

- Organize internal tooling by ownership ([#2735](https://github.com/juspay/connector-service/pull/2735)) ([`a859bd8`](https://github.com/juspay/connector-service/commit/a859bd87b6ff52278cdcdc767f477cbc4f675b90))

**Full Changelog:** [`2026.11.16.1...2026.11.16.2`](https://github.com/juspay/connector-service/compare/2026.11.16.1...2026.11.16.2)

- - -

## 2026.11.16.1

### Bug Fixes

- **enhancement:** Harden config overrides and source verification ([#2743](https://github.com/juspay/connector-service/pull/2743)) ([`d687ada`](https://github.com/juspay/connector-service/commit/d687adaaef53c1aa0c3a1b208356b7f9efe31f72))

**Full Changelog:** [`2026.11.16.0...2026.11.16.1`](https://github.com/juspay/connector-service/compare/2026.11.16.0...2026.11.16.1)

- - -

## 2026.11.16.0

### Features

- **connector:** [Checkout] support account-specific payment hosts ([#2721](https://github.com/juspay/connector-service/pull/2721)) ([`f9f77ee`](https://github.com/juspay/connector-service/commit/f9f77ee6a042f7083135d557b08fa52dddb33ce4))

**Full Changelog:** [`2026.11.15.0...2026.11.16.0`](https://github.com/juspay/connector-service/compare/2026.11.15.0...2026.11.16.0)

- - -

## 2026.11.15.0

### Features

- **connector:** Add support for decoding legacy JSON order info meta… ([#2748](https://github.com/juspay/connector-service/pull/2748)) ([`3463cf9`](https://github.com/juspay/connector-service/commit/3463cf9a46552bd58c80b2f5c203911a044046b0))

**Full Changelog:** [`2026.11.13.1...2026.11.15.0`](https://github.com/juspay/connector-service/compare/2026.11.13.1...2026.11.15.0)

- - -

## 2026.11.13.1

### Features

- **connector:** Add Worldpay XML incoming webhooks ([#2719](https://github.com/juspay/connector-service/pull/2719)) ([`c8d4e55`](https://github.com/juspay/connector-service/commit/c8d4e5561baa18424361407de3842acc998d7add))

### Refactors

- **connector:** Enhancement on PreRiskCheckRequest and clearsale ([#2734](https://github.com/juspay/connector-service/pull/2734)) ([`ca024c8`](https://github.com/juspay/connector-service/commit/ca024c8c1621da0091fb1c0d4a84cf76b8995d22))

**Full Changelog:** [`2026.11.13.0...2026.11.13.1`](https://github.com/juspay/connector-service/compare/2026.11.13.0...2026.11.13.1)

- - -

## 2026.11.13.0

### Features

- **rapyd:** Add incoming webhooks ([#2724](https://github.com/juspay/connector-service/pull/2724)) ([`0630cb0`](https://github.com/juspay/connector-service/commit/0630cb0a30f475240bb9889e552dd311a3c5d691))

### Bug Fixes

- **paco:** Map acquirer failure to payment failure ([#2717](https://github.com/juspay/connector-service/pull/2717)) ([`b3a3c8b`](https://github.com/juspay/connector-service/commit/b3a3c8bbd63c3dfb72128281dec6aefbb6c15b69))

### Miscellaneous Tasks

- **tests:** Consolidate regression tests under tests ([#2720](https://github.com/juspay/connector-service/pull/2720)) ([`d25e67e`](https://github.com/juspay/connector-service/commit/d25e67e6c521acf638bc31ad776f5be3e9f28866))

### Build System / Dependencies

- **docker:** Find the descriptor by name instead of by cargo's build-dir layout ([#2744](https://github.com/juspay/connector-service/pull/2744)) ([`1ad23dd`](https://github.com/juspay/connector-service/commit/1ad23dd144e7b26d564d68259158b12164e06421))

**Full Changelog:** [`2026.11.12.2...2026.11.13.0`](https://github.com/juspay/connector-service/compare/2026.11.12.2...2026.11.13.0)

- - -

## 2026.11.12.2

### Features

- **connector:**
  - Add moneris pass through 3DS and connector 3DS flow ([#2714](https://github.com/juspay/connector-service/pull/2714)) ([`b8093d9`](https://github.com/juspay/connector-service/commit/b8093d96e4082738f8f3d4f1b10e47602977bc82))
  - Add worldpay raft refund reversal flow ([#2700](https://github.com/juspay/connector-service/pull/2700)) ([`495843e`](https://github.com/juspay/connector-service/commit/495843e7ca99fb095445d83be59332c1509f1a90))

### Bug Fixes

- **connector:** [WorldpayXML] make AFT postcodes optional ([#2727](https://github.com/juspay/connector-service/pull/2727)) ([`19eafb6`](https://github.com/juspay/connector-service/commit/19eafb66d30ebf29df29f0e5d39f5a964813154c))
- **deps:** Bump @vitejs/plugin-react for vite 8 in medusa test client ([#2731](https://github.com/juspay/connector-service/pull/2731)) ([`bed30b6`](https://github.com/juspay/connector-service/commit/bed30b6542142ac8c1f89a7384030d80e15edc71))
- **medusa:** Persist only expected session fields and map partial payment statuses ([#2729](https://github.com/juspay/connector-service/pull/2729)) ([`fc0d044`](https://github.com/juspay/connector-service/commit/fc0d0440005673caf604e60eaa7749664f4161b2))
- **proto:** Rename PaymentMethodType KLARNA/MIFINITY to their category-suffixed form ([#2402](https://github.com/juspay/connector-service/pull/2402)) ([`dc9eef6`](https://github.com/juspay/connector-service/commit/dc9eef6b6515217061e83256c39df6370a3ae1d7))
- Carry customer and address details within the L2/L3 protobuf ([#2730](https://github.com/juspay/connector-service/pull/2730)) ([`087acc5`](https://github.com/juspay/connector-service/commit/087acc5af61c209a6ff68bf5c7674ea265d902bd))

### Miscellaneous Tasks

- **deps:** Clear npm audit and install-script warnings in medusa workspace ([#2732](https://github.com/juspay/connector-service/pull/2732)) ([`4fe9e30`](https://github.com/juspay/connector-service/commit/4fe9e3024cc32f68f61fe3057630e9e5ab02640d))
- **webhook:** Remove unused code ([#2728](https://github.com/juspay/connector-service/pull/2728)) ([`5858bdc`](https://github.com/juspay/connector-service/commit/5858bdcf9d3c88b9b74439726f0f93da7aa2a635))

**Full Changelog:** [`2026.11.12.1...2026.11.12.2`](https://github.com/juspay/connector-service/compare/2026.11.12.1...2026.11.12.2)

- - -

## 2026.11.12.1

### Features

- **connector:** Omit ecommerce_indicator for raft unscheduled cof ([#2725](https://github.com/juspay/connector-service/pull/2725)) ([`278a424`](https://github.com/juspay/connector-service/commit/278a42491c59e918aa381c797bcca2920ac0d4b4))

### Bug Fixes

- **connector:** [checkout] pass browser info and handle name verification check ([#2723](https://github.com/juspay/connector-service/pull/2723)) ([`fd4249e`](https://github.com/juspay/connector-service/commit/fd4249efca21efa3dbd7a9d5dfb2a6445d6b9e80))

**Full Changelog:** [`2026.11.12.0...2026.11.12.1`](https://github.com/juspay/connector-service/compare/2026.11.12.0...2026.11.12.1)

- - -

## 2026.11.12.0

### Features

- **connector:** [Stripe] support card_with_no_cvc in authorize, setup_mandate and tokenization ([#2713](https://github.com/juspay/connector-service/pull/2713)) ([`fe803d0`](https://github.com/juspay/connector-service/commit/fe803d0cc9bb4160fcfbbdae9df9274fd0b63083))

### Bug Fixes

- **connector:** [Elavon PG] default credentialOnFileType to unscheduled ([#2718](https://github.com/juspay/connector-service/pull/2718)) ([`8e9bea1`](https://github.com/juspay/connector-service/commit/8e9bea1b8326eaa57f5eac00ddf405cbc4955a77))

### Refactors

- **money:** Enforce domain construction boundary ([#2642](https://github.com/juspay/connector-service/pull/2642)) ([`791381d`](https://github.com/juspay/connector-service/commit/791381d9850159bb2486d6db15695029fd06b009))

**Full Changelog:** [`2026.11.10.0...2026.11.12.0`](https://github.com/juspay/connector-service/compare/2026.11.10.0...2026.11.12.0)

- - -

## 2026.11.10.0

### Features

- **connector:** Add Fiserv Commercehub void post capture & Incremental auth flow ([#2708](https://github.com/juspay/connector-service/pull/2708)) ([`e83560f`](https://github.com/juspay/connector-service/commit/e83560fecd1e6b944689c22bb9cfb6c8476787ba))

### Refactors

- **connector:** [clearsale_br] update on connections and items h… ([#2710](https://github.com/juspay/connector-service/pull/2710)) ([`866a823`](https://github.com/juspay/connector-service/commit/866a823043781e26e1da148119b888f6c3ceaa23))

**Full Changelog:** [`2026.11.09.0...2026.11.10.0`](https://github.com/juspay/connector-service/compare/2026.11.09.0...2026.11.10.0)

- - -

## 2026.11.09.0

### Features

- **connector:**
  - [Authorizedotnet] support MOTO payments ([#2695](https://github.com/juspay/connector-service/pull/2695)) ([`8148957`](https://github.com/juspay/connector-service/commit/814895773ad6c6d7c250c02510dea33a9cb2e81e))
  - Add moneris IncrementalAuthorization flow ([#2711](https://github.com/juspay/connector-service/pull/2711)) ([`e218ddd`](https://github.com/juspay/connector-service/commit/e218ddd1376213b2f6c2a5bb2e9fde6c4a6a7a8e))

### Bug Fixes

- **telemetry:** Upgrade direct OpenTelemetry runtime ([#2707](https://github.com/juspay/connector-service/pull/2707)) ([`95d617c`](https://github.com/juspay/connector-service/commit/95d617c8ef0e35b78a9ab73edb49c879d6aab5ea))

### Miscellaneous Tasks

- **ci:** Pin download-artifact release ([#2712](https://github.com/juspay/connector-service/pull/2712)) ([`7a841d2`](https://github.com/juspay/connector-service/commit/7a841d2670e6f93dddd54c17c0888a80bae96807))
- **deps:** Update Superposition runtime dependencies ([#2702](https://github.com/juspay/connector-service/pull/2702)) ([`c1d731e`](https://github.com/juspay/connector-service/commit/c1d731e4a0b5a81b7455eaa2e8fd2351b049cc6c))

**Full Changelog:** [`2026.11.06.2...2026.11.09.0`](https://github.com/juspay/connector-service/compare/2026.11.06.2...2026.11.09.0)

- - -

## 2026.11.06.2

### Features

- **connector:** [Checkout] add Apple Pay wallet payout transfers ([#2692](https://github.com/juspay/connector-service/pull/2692)) ([`74fcb16`](https://github.com/juspay/connector-service/commit/74fcb163e08dd7a23ed0cfc32bfb52bd00f33228))

### Bug Fixes

- **connector:** [Authorizedotnet] check decrypted Apple Pay cryptogram and reject it in SetupMandate ([#2589](https://github.com/juspay/connector-service/pull/2589)) ([`02b6104`](https://github.com/juspay/connector-service/commit/02b61049e847c39514879885eb167385680164ff))
- **rapyd:** Correct card, wallet and refund edge cases ([#2660](https://github.com/juspay/connector-service/pull/2660)) ([`d85e7c5`](https://github.com/juspay/connector-service/commit/d85e7c58bf615bfb4081a82e0d9b9bdbd3863483))

### Refactors

- **sdk:** Remove unused legacy Python gRPC client ([#2689](https://github.com/juspay/connector-service/pull/2689)) ([`86a2062`](https://github.com/juspay/connector-service/commit/86a2062c31c99276a68a80bb1d2204abc6b5d451))

### Miscellaneous Tasks

- **grace:** Remove stale npm lockfile ([#2706](https://github.com/juspay/connector-service/pull/2706)) ([`d6e578f`](https://github.com/juspay/connector-service/commit/d6e578fb079e632df4c98410a49e03689784b7cf))

### Build System / Dependencies

- **docker:** Narrow runtime build inputs ([#2649](https://github.com/juspay/connector-service/pull/2649)) ([`749c081`](https://github.com/juspay/connector-service/commit/749c0811b2cda9772caa758663f95300166bf8a9))

**Full Changelog:** [`2026.11.06.1...2026.11.06.2`](https://github.com/juspay/connector-service/compare/2026.11.06.1...2026.11.06.2)

- - -

## 2026.11.06.1

### Features

- **rapyd:**
  - Send wallet recurring purpose marker ([#2654](https://github.com/juspay/connector-service/pull/2654)) ([`a108579`](https://github.com/juspay/connector-service/commit/a108579aa86219a1e6e335165e6ead16156fc4cc))
  - Charge external network tokens ([#2655](https://github.com/juspay/connector-service/pull/2655)) ([`a965af9`](https://github.com/juspay/connector-service/commit/a965af9fea03c99395ddf7db1801a54b4da87677))

### Bug Fixes

- **connectors:** Enable jsonwebtoken crypto provider ([#2705](https://github.com/juspay/connector-service/pull/2705)) ([`96fe24d`](https://github.com/juspay/connector-service/commit/96fe24da2d733b3f2fd6f4b3f02f94f6ed58a74f))
- **deps:** Apply compatible Rust security patches ([#2684](https://github.com/juspay/connector-service/pull/2684)) ([`cb005a2`](https://github.com/juspay/connector-service/commit/cb005a286fad67b320bbda3ad48eb059814a9702))

### Refactors

- **connector:** Travel_class enum to free-form string on TravelSegment ([#2704](https://github.com/juspay/connector-service/pull/2704)) ([`017dfac`](https://github.com/juspay/connector-service/commit/017dfac529b462b729742242c58e5d9526267d7c))

**Full Changelog:** [`2026.11.06.0...2026.11.06.1`](https://github.com/juspay/connector-service/compare/2026.11.06.0...2026.11.06.1)

- - -

## 2026.11.06.0

### Testing

- **e2e:** Add Adyen one-time card payment ([#2636](https://github.com/juspay/connector-service/pull/2636)) ([`39e279e`](https://github.com/juspay/connector-service/commit/39e279ec18c5882379b75f462c18b1576056796d))

**Full Changelog:** [`2026.11.05.2...2026.11.06.0`](https://github.com/juspay/connector-service/compare/2026.11.05.2...2026.11.06.0)

- - -

## 2026.11.05.2

### Bug Fixes

- **connector:** [stripe] zero-pad single-digit eci for decrypted apple pay / google pay tokens ([#2701](https://github.com/juspay/connector-service/pull/2701)) ([`3d36b63`](https://github.com/juspay/connector-service/commit/3d36b632d98289b9871264accbb5bd140f272349))
- **deps:** Upgrade jsonwebtoken to version 10 ([#2687](https://github.com/juspay/connector-service/pull/2687)) ([`b775bc4`](https://github.com/juspay/connector-service/commit/b775bc4a1914578d70a0ec06aaf7ec6fe20d51cb))

### Build System / Dependencies

- **deps-dev:** Bump vite from 6.4.4 to 6.4.5 in /grace/grace-workspace/packages/dashboard in the npm_and_yarn group across 1 directory ([#2671](https://github.com/juspay/connector-service/pull/2671)) ([`82c16f0`](https://github.com/juspay/connector-service/commit/82c16f04e6234c2264c6c17f410b8f09ef5f3750))

**Full Changelog:** [`2026.11.05.1...2026.11.05.2`](https://github.com/juspay/connector-service/compare/2026.11.05.1...2026.11.05.2)

- - -

## 2026.11.05.1

### Features

- **connector:**
  - Fiserv commercehub pass through 3DS, googlepay setup mandate & over capture ([#2679](https://github.com/juspay/connector-service/pull/2679)) ([`6aad14e`](https://github.com/juspay/connector-service/commit/6aad14edd100f472e264dd3b8aab1a9b40c14e5c))
  - [Nuvei] extend REST 1.0 payment flows ([#2662](https://github.com/juspay/connector-service/pull/2662)) ([`857c315`](https://github.com/juspay/connector-service/commit/857c315148bbd80d2c60807d854d7aafd4d8abd1))
  - [ClearSaleBr] Source reservationDate from travel data instead of connector_feature_data ([#2696](https://github.com/juspay/connector-service/pull/2696)) ([`d4f6d67`](https://github.com/juspay/connector-service/commit/d4f6d67a6621b25b299901c481cdf7177c503cc1))
- **rapyd:** Pass through external 3DS authentication results ([#2653](https://github.com/juspay/connector-service/pull/2653)) ([`1dfadb8`](https://github.com/juspay/connector-service/commit/1dfadb8f11e3ebf9103d62590c4e3315ab391fde))

### Bug Fixes

- **deps:**
  - Update Rustls to 0.23.46 ([#2650](https://github.com/juspay/connector-service/pull/2650)) ([`be007fa`](https://github.com/juspay/connector-service/commit/be007fa12fa0de0a8c558e791e0046650f6e0595))
  - Upgrade Prometheus protobuf runtime ([#2685](https://github.com/juspay/connector-service/pull/2685)) ([`1eecf79`](https://github.com/juspay/connector-service/commit/1eecf7907c3a579b5274a315c7f33a12fd5d214a))
  - Remove unused transitive Diesel ([#2688](https://github.com/juspay/connector-service/pull/2688)) ([`51f619f`](https://github.com/juspay/connector-service/commit/51f619f8323f77d21fa0c01568f2e1e9a2c70e7a))
  - Migrate dashboard to React Router 7 ([#2686](https://github.com/juspay/connector-service/pull/2686)) ([`1f9ca2b`](https://github.com/juspay/connector-service/commit/1f9ca2bc76eca35454e014ef7645d6feadaa5b33))
- **fiservcommercehub:** Preserve sync reference on errors ([#2680](https://github.com/juspay/connector-service/pull/2680)) ([`276f911`](https://github.com/juspay/connector-service/commit/276f911fa4303acd1bfb241cb86eaa6930ba3c0b))
- **grace:** Require auth on the supervisor control socket ([#2694](https://github.com/juspay/connector-service/pull/2694)) ([`514fef9`](https://github.com/juspay/connector-service/commit/514fef9ee4a6b83bf76139f1382ed080e0fbe146))

**Full Changelog:** [`2026.11.05.0...2026.11.05.1`](https://github.com/juspay/connector-service/compare/2026.11.05.0...2026.11.05.1)

- - -

## 2026.11.05.0

### Features

- **connector:**
  - Remove mandate metadata and preserve follow-up flows ([#2673](https://github.com/juspay/connector-service/pull/2673)) ([`7583b86`](https://github.com/juspay/connector-service/commit/7583b867c123a9b8ab3549bf3d703090e60ce46a))
  - [Elavon PG] move recurring payments to stored cards ([#2678](https://github.com/juspay/connector-service/pull/2678)) ([`64d56dd`](https://github.com/juspay/connector-service/commit/64d56dd0461beb635a8ecf601261f1388a7290ce))
  - [Checkout] live-verified card, wallet, mandate and dispute flows ([#2566](https://github.com/juspay/connector-service/pull/2566)) ([`3f34bfc`](https://github.com/juspay/connector-service/commit/3f34bfc48197d883792ebb2b5e413e17e3b33763))
- **flywire:** Enable checkout payment methods ([#2682](https://github.com/juspay/connector-service/pull/2682)) ([`0137e4d`](https://github.com/juspay/connector-service/commit/0137e4d2ab0a7727b067ce979fca6f3fa9abda00))
- **interpayments:** Add surcharge refund init and complete flows ([#2640](https://github.com/juspay/connector-service/pull/2640)) ([`3a019bd`](https://github.com/juspay/connector-service/commit/3a019bd1a01a1ff8a534317aed6e2614f503978a))

### Refactors

- **grace:** Cut PR descriptions to flows and per-flow test calls ([#2681](https://github.com/juspay/connector-service/pull/2681)) ([`dd3eaa1`](https://github.com/juspay/connector-service/commit/dd3eaa1e1101da583636bf6a51bf9b02d6bf3f37))

**Full Changelog:** [`2026.11.04.2...2026.11.05.0`](https://github.com/juspay/connector-service/compare/2026.11.04.2...2026.11.05.0)

- - -

## 2026.11.04.2

### Features

- **connector:** [JPMorgan] Support proxy MIT payments with Safetech tokens ([#2611](https://github.com/juspay/connector-service/pull/2611)) ([`8bb8925`](https://github.com/juspay/connector-service/commit/8bb8925c0be85dad6c3e241ff6fd4999c0e1b44a))

### Bug Fixes

- **connector:** Correct Worldpay RAFT COF request data ([#2677](https://github.com/juspay/connector-service/pull/2677)) ([`7104997`](https://github.com/juspay/connector-service/commit/7104997e039691a446dc9aac7f513358d575510a))
- **fiservcommercehub:**
  - Handle empty payment sync results ([#2672](https://github.com/juspay/connector-service/pull/2672)) ([`857f473`](https://github.com/juspay/connector-service/commit/857f4738d8f04571c42f8533ad2b550ebaa685ab))
  - Handle empty payment sync results ([#2672](https://github.com/juspay/connector-service/pull/2672)) ([`fef822e`](https://github.com/juspay/connector-service/commit/fef822eb1d27d1730f3da0e22e636549e46e519d))

**Full Changelog:** [`2026.11.04.1...2026.11.04.2`](https://github.com/juspay/connector-service/compare/2026.11.04.1...2026.11.04.2)

- - -

## 2026.11.04.1

### Features

- Add backward compatible billing state details ([#2583](https://github.com/juspay/connector-service/pull/2583)) ([`1bea53f`](https://github.com/juspay/connector-service/commit/1bea53fa893bbd3215a0e083066bb0b437dbdd69))

### Bug Fixes

- **connector:** Tamara array webhook data ([#2674](https://github.com/juspay/connector-service/pull/2674)) ([`4f7614d`](https://github.com/juspay/connector-service/commit/4f7614d7269f5aea16f1f2485a1666f1d85bb572))
- **core/connector:** Rename enable_ani_check flag to enable_account_name_verification ([#2676](https://github.com/juspay/connector-service/pull/2676)) ([`89b2350`](https://github.com/juspay/connector-service/commit/89b23503ec3d9a4f8a5e7c8019fe35449fe32e63))

**Full Changelog:** [`2026.11.04.0...2026.11.04.1`](https://github.com/juspay/connector-service/compare/2026.11.04.0...2026.11.04.1)

- - -

## 2026.11.04.0

### Features

- **connector:** [Elavon PG] add zero-amount SetupMandate and recurring wallet CIT ([#2670](https://github.com/juspay/connector-service/pull/2670)) ([`190bcef`](https://github.com/juspay/connector-service/commit/190bceffa51267ce43acb3cc7b379ef2f63b97e4))
- **connector/core:** [checkout] add ani check support and extend payment check to wallets ([#2675](https://github.com/juspay/connector-service/pull/2675)) ([`7972dd4`](https://github.com/juspay/connector-service/commit/7972dd49347db6c1fbb4b1c7117e97080a45e775))
- **observability:** Log composite requests at the service boundary ([#2665](https://github.com/juspay/connector-service/pull/2665)) ([`9068ba1`](https://github.com/juspay/connector-service/commit/9068ba1549cb099ac2d0eb932d7b70db42e86b11))

**Full Changelog:** [`2026.11.03.0...2026.11.04.0`](https://github.com/juspay/connector-service/compare/2026.11.03.0...2026.11.04.0)

- - -

## 2026.11.03.0

### Features

- **connector:**
  - [Worldpayvantiv] support per-currency merchant IDs via merchant_id_by_currency ([#2659](https://github.com/juspay/connector-service/pull/2659)) ([`8083883`](https://github.com/juspay/connector-service/commit/8083883a29cd729750e65be0def6a4dea3dbce55))
  - Handle 2xx error response for raft ([#2667](https://github.com/juspay/connector-service/pull/2667)) ([`199bb0e`](https://github.com/juspay/connector-service/commit/199bb0e708429e18bd363056071d3115c632fa72))
  - Upgrade adyen version from 68 to 72 ([#2539](https://github.com/juspay/connector-service/pull/2539)) ([`ea01201`](https://github.com/juspay/connector-service/commit/ea01201a87b7184eef4a08409d5495ac2bbfed4e))

### Bug Fixes

- **grace:** Add fail-closed checks to public GitHub output ([#2666](https://github.com/juspay/connector-service/pull/2666)) ([`a982f5b`](https://github.com/juspay/connector-service/commit/a982f5b80db41834e52be555130ce8d813b994b4))

**Full Changelog:** [`2026.11.02.3...2026.11.03.0`](https://github.com/juspay/connector-service/compare/2026.11.02.3...2026.11.03.0)

- - -

## 2026.11.02.3

### Features

- **connector:** [Stripe] send decrypted Apple Pay / Google Pay as network tokens in Authorize and SetupRecurring ([#2645](https://github.com/juspay/connector-service/pull/2645)) ([`688ed59`](https://github.com/juspay/connector-service/commit/688ed599272b034bfb7b880cd229deb21f059847))

### Miscellaneous Tasks

- **superposition:** Bump superposition_provider to 0.118.2 and use millisecond polling config ([#2567](https://github.com/juspay/connector-service/pull/2567)) ([`14dfe97`](https://github.com/juspay/connector-service/commit/14dfe97fbcde565b609ad14e2d7a167882a05cfb))

**Full Changelog:** [`2026.11.02.2...2026.11.02.3`](https://github.com/juspay/connector-service/compare/2026.11.02.2...2026.11.02.3)

- - -

## 2026.11.02.2

### Features

- **connector:** [JPMorgan] support stored credential and additional fixes ([#2663](https://github.com/juspay/connector-service/pull/2663)) ([`aa5ed61`](https://github.com/juspay/connector-service/commit/aa5ed61d35c1ea812ed2905705e431ecafd87e9b))

**Full Changelog:** [`2026.11.02.1...2026.11.02.2`](https://github.com/juspay/connector-service/compare/2026.11.02.1...2026.11.02.2)

- - -

## 2026.11.02.1

### Bug Fixes

- Align dispute IDs and connector payloads with service conventions ([#2661](https://github.com/juspay/connector-service/pull/2661)) ([`e8ac485`](https://github.com/juspay/connector-service/commit/e8ac4854d58267404f700e6be883aabc6ab13b82))

**Full Changelog:** [`2026.11.02.0...2026.11.02.1`](https://github.com/juspay/connector-service/compare/2026.11.02.0...2026.11.02.1)

- - -

## 2026.11.02.0

### Features

- **reddot:** Add Red Dot Payment connector ([#2334](https://github.com/juspay/connector-service/pull/2334)) ([`b9ab759`](https://github.com/juspay/connector-service/commit/b9ab759f72a609c808002058b021dbf8433d52b9))
- Move dispute messages into dispute.proto ([#2643](https://github.com/juspay/connector-service/pull/2643)) ([`e2625fc`](https://github.com/juspay/connector-service/commit/e2625fc4e5abfa26a34a868f62def7931c38eb58))

**Full Changelog:** [`2026.10.30.1...2026.11.02.0`](https://github.com/juspay/connector-service/compare/2026.10.30.1...2026.11.02.0)

- - -

## 2026.10.30.1

### Features

- **connector:** [Nexixpay] add 9 flows (ThreeDS, IncomingWebhook, PSync, Capture, Void, ...) ([#2601](https://github.com/juspay/connector-service/pull/2601)) ([`e8105aa`](https://github.com/juspay/connector-service/commit/e8105aababe560fdde15efdbe67397a462b59feb))

### Bug Fixes

- **connector:**
  - Worldpay RAFT partial-approval handling and Mastercard TLID lifecycle metadata ([#2652](https://github.com/juspay/connector-service/pull/2652)) ([`d87626e`](https://github.com/juspay/connector-service/commit/d87626e343743d80bd4e03c053b73fe7e772c653))
  - [Ilixium] send billing province as ISO 3166-2 code ([#2651](https://github.com/juspay/connector-service/pull/2651)) ([`025f91d`](https://github.com/juspay/connector-service/commit/025f91dc761f45b258569de5b0df6f6480c4698f))

**Full Changelog:** [`2026.10.30.0...2026.10.30.1`](https://github.com/juspay/connector-service/compare/2026.10.30.0...2026.10.30.1)

- - -

## 2026.10.30.0

### Features

- **connector:**
  - [JPMorgan] Add support for partial auth, statement descriptor and issuer details ([#2598](https://github.com/juspay/connector-service/pull/2598)) ([`6d53d6d`](https://github.com/juspay/connector-service/commit/6d53d6dbd77f30f943b13b9218f82d8aef1f0983))
  - [PPRO] add Satispay Intent and QR support ([#2018](https://github.com/juspay/connector-service/pull/2018)) ([`4c7a094`](https://github.com/juspay/connector-service/commit/4c7a094f35b25c19f678028f87b42369dcb54d25))
  - [Noon] add 10 flows (Authorize, PSync, Capture, Void, Refund, RSync, ...) ([#2577](https://github.com/juspay/connector-service/pull/2577)) ([`190232b`](https://github.com/juspay/connector-service/commit/190232ba063e17349267b352104fc5323e373eef))
  - Add Worldpay raft network token cit and mit flow ([#2635](https://github.com/juspay/connector-service/pull/2635)) ([`1cabb5c`](https://github.com/juspay/connector-service/commit/1cabb5c6fbfa61ccbe3ab65ae4ee29bc2135ab38))
  - Tamara riskdata ([#2582](https://github.com/juspay/connector-service/pull/2582)) ([`5b10ef5`](https://github.com/juspay/connector-service/commit/5b10ef5a617e7a1993e78509164a195f2a599251))
  - Add Betterpayment Wero integration ([#2465](https://github.com/juspay/connector-service/pull/2465)) ([`fe20bb1`](https://github.com/juspay/connector-service/commit/fe20bb134077acc2f0148a4705b6bc64485cd5d0))
- **observability:** Expose outgoing API overhead for composite calls ([#2594](https://github.com/juspay/connector-service/pull/2594)) ([`86921ee`](https://github.com/juspay/connector-service/commit/86921eeb10500e905bd41f57921e9e05fe81efd3))

### Bug Fixes

- **fiservcommercehub:** Classify oversized RSA payloads as invalid input ([#2580](https://github.com/juspay/connector-service/pull/2580)) ([`225ed26`](https://github.com/juspay/connector-service/commit/225ed26a32c5753963c218a047a33ea29e7a02da))
- **santander:** Prefer ISPB for Pix payouts and map error statuses ([#2646](https://github.com/juspay/connector-service/pull/2646)) ([`8da24b3`](https://github.com/juspay/connector-service/commit/8da24b335781d591d7f662cf1728f3f1a7385f40))
- **test:** Keep certification diagnostics local ([#2638](https://github.com/juspay/connector-service/pull/2638)) ([`95bd04d`](https://github.com/juspay/connector-service/commit/95bd04d98172822718bc42c8a96b8b5b6fa7a8d1))

### Refactors

- **psync:** Require explicit reference validation ([#2641](https://github.com/juspay/connector-service/pull/2641)) ([`0dcb463`](https://github.com/juspay/connector-service/commit/0dcb463f7199de188b7c61f36bf2e9424d9a4c47))

**Full Changelog:** [`2026.10.29.0...2026.10.30.0`](https://github.com/juspay/connector-service/compare/2026.10.29.0...2026.10.30.0)

- - -

## 2026.10.29.0

### Refactors

- **common_utils:** Use Money in amount converters ([#2600](https://github.com/juspay/connector-service/pull/2600)) ([`246bc1e`](https://github.com/juspay/connector-service/commit/246bc1e3f12854e14f22eec7df52a18c387547f4))

**Full Changelog:** [`2026.10.28.1...2026.10.29.0`](https://github.com/juspay/connector-service/compare/2026.10.28.1...2026.10.29.0)

- - -

## 2026.10.28.1

### Features

- **connector:**
  - [Ecommpay] add card, 3DS, mandate, refund, void and webhook flows ([#2561](https://github.com/juspay/connector-service/pull/2561)) ([`72b864c`](https://github.com/juspay/connector-service/commit/72b864ccf47b3b7798e8eda636f180109a7b63cc))
  - [ClearSaleBR] add ClearSale Brazil FRM connector for PreRiskCheck ([#2639](https://github.com/juspay/connector-service/pull/2639)) ([`ca26630`](https://github.com/juspay/connector-service/commit/ca266309346e03472ab680b528326b6ea2831f39))
- Adding superposition url for sbx ([#2637](https://github.com/juspay/connector-service/pull/2637)) ([`c6bf64a`](https://github.com/juspay/connector-service/commit/c6bf64ad1e378b3b553b79906d5b6626f6a19600))

**Full Changelog:** [`2026.10.28.0...2026.10.28.1`](https://github.com/juspay/connector-service/compare/2026.10.28.0...2026.10.28.1)

- - -

## 2026.10.28.0

### Features

- **connector:**
  - Add JPMorgan card 3DS pass-through ([#2469](https://github.com/juspay/connector-service/pull/2469)) ([`6620ef5`](https://github.com/juspay/connector-service/commit/6620ef5e9406f97d38ca202183480bd46b557a9f))
  - [Novalnet] add 11 flows (Authorize, PSync, Capture, Void, Refund, RSync) ([#2587](https://github.com/juspay/connector-service/pull/2587)) ([`3567034`](https://github.com/juspay/connector-service/commit/3567034b29d54a41ad9506dd9bd54cdda7b8c994))
  - [Elavon PG] add recurring cards (CIT/MIT + NTID) and pre-decrypted Apple Pay / Google Pay ([#2571](https://github.com/juspay/connector-service/pull/2571)) ([`5bcf2f8`](https://github.com/juspay/connector-service/commit/5bcf2f89fb132e7416d2c94f0779213bebfd622f))
  - Add void post capture support for worldpay raft ([#2596](https://github.com/juspay/connector-service/pull/2596)) ([`65f5094`](https://github.com/juspay/connector-service/commit/65f5094bbfb663add8ee8a5c09400ad89afb56e8))

**Full Changelog:** [`2026.10.27.2...2026.10.28.0`](https://github.com/juspay/connector-service/compare/2026.10.27.2...2026.10.28.0)

- - -

## 2026.10.27.2

### Features

- **connector:** [JPMorgan] Add support for L2L3 data ([#2572](https://github.com/juspay/connector-service/pull/2572)) ([`db4c3ff`](https://github.com/juspay/connector-service/commit/db4c3ffe6f03dc15cd54cebea43bf2e8f2e3f31d))

### Bug Fixes

- **connector:**
  - [Citigate] sync by MerchantRef when there is no connector transaction id ([#2606](https://github.com/juspay/connector-service/pull/2606)) ([`d41d979`](https://github.com/juspay/connector-service/commit/d41d9797cc673cb17167feee4b22582d62b5c5e3))
  - [fiuu] fall back to the request email on recurring payments ([#2518](https://github.com/juspay/connector-service/pull/2518)) ([`82d6585`](https://github.com/juspay/connector-service/commit/82d6585e574bdbdf17588c300977f8d65fac225b))
- **framework:** Run GRACE on arm64 macOS (grace/ only) ([#2605](https://github.com/juspay/connector-service/pull/2605)) ([`3a8a944`](https://github.com/juspay/connector-service/commit/3a8a944b53dbf9604f18406b2146af9b31127377))
- **security:** Require patched Node for Prism npm and Medusa ([#2631](https://github.com/juspay/connector-service/pull/2631)) ([`e139402`](https://github.com/juspay/connector-service/commit/e13940218610eae2a817af9b958805a8b6d967ae))

**Full Changelog:** [`2026.10.27.1...2026.10.27.2`](https://github.com/juspay/connector-service/compare/2026.10.27.1...2026.10.27.2)

- - -

## 2026.10.27.1

### Bug Fixes

- **connector:** Tamara basket added fallback ([#2595](https://github.com/juspay/connector-service/pull/2595)) ([`429bab5`](https://github.com/juspay/connector-service/commit/429bab5f072c5d2c601096b43a6cf1ca305c8612))

### Refactors

- **core:** Return post-capture void outcome as post_capture_void_status instead of payment_status ([#2527](https://github.com/juspay/connector-service/pull/2527)) ([`775c5f8`](https://github.com/juspay/connector-service/commit/775c5f819046ebb98d27863ead2241eb28204c33))

**Full Changelog:** [`2026.10.27.0...2026.10.27.1`](https://github.com/juspay/connector-service/compare/2026.10.27.0...2026.10.27.1)

- - -

## 2026.10.27.0

### Features

- **connector:** [Datatrans] support MCP request mapping ([#2570](https://github.com/juspay/connector-service/pull/2570)) ([`1c3146c`](https://github.com/juspay/connector-service/commit/1c3146c0884d42a21258cdb967eada3e3608c9ef))

### Bug Fixes

- **ci:** Restrict PR title workflow permissions ([#2628](https://github.com/juspay/connector-service/pull/2628)) ([`7740417`](https://github.com/juspay/connector-service/commit/7740417e3555a6146b841b3ab7774da4273318db))
- **deps:** Update dashboard vite to 6.4.4 ([#2630](https://github.com/juspay/connector-service/pull/2630)) ([`6348451`](https://github.com/juspay/connector-service/commit/6348451fe6ae4c35c08fd88519565bd1bd2e89e3))
- **grace:** Address CodeQL parsing and Markdown findings ([#2618](https://github.com/juspay/connector-service/pull/2618)) ([`22e7f6c`](https://github.com/juspay/connector-service/commit/22e7f6cae61397a6a321d3596406ad370dd342c4))
- **grace/dashboard:** Validate URLs flagged by CodeQL ([#2617](https://github.com/juspay/connector-service/pull/2617)) ([`1ba614d`](https://github.com/juspay/connector-service/commit/1ba614d561e3f7042e5c41e11d2294cb55f554b0))
- **paytm:** Validate AES key lengths ([#2625](https://github.com/juspay/connector-service/pull/2625)) ([`1f9ada8`](https://github.com/juspay/connector-service/commit/1f9ada8d53dfff9100c0c99b1b2a6d8b76d682af))

### Refactors

- **grace:** Remove unused mock-server generation step ([#2609](https://github.com/juspay/connector-service/pull/2609)) ([`6b6bfde`](https://github.com/juspay/connector-service/commit/6b6bfdea6db6823acab3178b5de07d02e000c962))

**Full Changelog:** [`2026.10.26.0...2026.10.27.0`](https://github.com/juspay/connector-service/compare/2026.10.26.0...2026.10.27.0)

- - -

## 2026.10.26.0

### Features

- **common_utils:** Add connector minor unit amount type ([#2599](https://github.com/juspay/connector-service/pull/2599)) ([`ea9d71c`](https://github.com/juspay/connector-service/commit/ea9d71c2726ea6cef380adab49c1af448f6f5e8f))
- **connector:**
  - Pass card details in subsequent flows for Worldpay raft ([#2592](https://github.com/juspay/connector-service/pull/2592)) ([`7eb7676`](https://github.com/juspay/connector-service/commit/7eb76768fd283679ee1aab32bbf4552db22041af))
  - [JPMORGAN] support currency-specific merchant IDs and refund referencee ([#2540](https://github.com/juspay/connector-service/pull/2540)) ([`5c36d9a`](https://github.com/juspay/connector-service/commit/5c36d9ae0d467b343e8dc4ddd393688866676b7b))
- **framework:** Add integrity_specifications to allow amount mismatch in integrity checks ([#2382](https://github.com/juspay/connector-service/pull/2382)) ([`13df5db`](https://github.com/juspay/connector-service/commit/13df5db19fd08a6f04eacbf6be451059050c009f))

### Bug Fixes

- **ci:** Bind SDK release checkouts to workflow ref ([#2619](https://github.com/juspay/connector-service/pull/2619)) ([`cd7d43b`](https://github.com/juspay/connector-service/commit/cd7d43b1c70521a822b612221bdbab70b7039be6))
- **connector:**
  - [Ilixium] map connector message to error_reason, normalise billing province ([#2581](https://github.com/juspay/connector-service/pull/2581)) ([`77d29d0`](https://github.com/juspay/connector-service/commit/77d29d0460fc3f8ad477e661a9938e15368b86ef))
  - [Worldpayxml] return normalized card attributes ([#2466](https://github.com/juspay/connector-service/pull/2466)) ([`43f19af`](https://github.com/juspay/connector-service/commit/43f19af99bb71deae19c6a57446d5ba7c50d95e4))
- **deps:**
  - Override shell-quote to ^1.8.4 in grace-workspace ([#2616](https://github.com/juspay/connector-service/pull/2616)) ([`3ceaadd`](https://github.com/juspay/connector-service/commit/3ceaadd7e7fc847559be737f82c95bd24bb5af92))
  - Override handlebars and proxy-addr, drop medusa lockfile ([#2610](https://github.com/juspay/connector-service/pull/2610)) ([`c2ac5da`](https://github.com/juspay/connector-service/commit/c2ac5da09a21d3e41ffc1e382fc1b121ee3c4e47))
  - Override protobufjs to ^7.5.5 in legacy node-grpc-client ([#2614](https://github.com/juspay/connector-service/pull/2614)) ([`fe76ed0`](https://github.com/juspay/connector-service/commit/fe76ed0c8abdbaa941a85ac7361d41b2da9a2414))
  - Bump protobufjs to ^7.5.5 and drop JS SDK lockfile ([#2613](https://github.com/juspay/connector-service/pull/2613)) ([`49c24a5`](https://github.com/juspay/connector-service/commit/49c24a5a88236a4f223c95e85d3fd885bd44934b))
  - Bump netlify and override proxy-addr/tar in browser-automation-engine ([#2615](https://github.com/juspay/connector-service/pull/2615)) ([`8c6b291`](https://github.com/juspay/connector-service/commit/8c6b29154fd2449dfafe41fbbf4c42bd5329c221))
- **testing:** Isolate browser automation workers ([#2551](https://github.com/juspay/connector-service/pull/2551)) ([`e9504b1`](https://github.com/juspay/connector-service/commit/e9504b11647db630bfebc3805de37c58eec1bb56))

### Miscellaneous Tasks

- Remove Travelhub authorize issue note ([#2612](https://github.com/juspay/connector-service/pull/2612)) ([`dd337bb`](https://github.com/juspay/connector-service/commit/dd337bb1c2ac400ad0d969072430aa8c0fc63e59))

### Build System / Dependencies

- **deps:** Bump the npm_and_yarn group across 3 directories with 3 updates ([#2623](https://github.com/juspay/connector-service/pull/2623)) ([`6db6a67`](https://github.com/juspay/connector-service/commit/6db6a67947bfb23fefc100f4211e77177068c53a))

**Full Changelog:** [`2026.10.23.1...2026.10.26.0`](https://github.com/juspay/connector-service/compare/2026.10.23.1...2026.10.26.0)

- - -

## 2026.10.23.1

### Features

- **connector:** [Revolv3] Include processor name in connector metadata ([#2568](https://github.com/juspay/connector-service/pull/2568)) ([`493fc5e`](https://github.com/juspay/connector-service/commit/493fc5e75e2094d73bbb6dbddc8dd104b15a1a13))
- **jpmorgan:** Support direct network-reference MIT ([#2531](https://github.com/juspay/connector-service/pull/2531)) ([`3398252`](https://github.com/juspay/connector-service/commit/33982527f5a2c2552f743a65a3c02d114cdbcd0b))

### Bug Fixes

- **connector:** Tamara basketinfo fix ([#2549](https://github.com/juspay/connector-service/pull/2549)) ([`29858e5`](https://github.com/juspay/connector-service/commit/29858e5438bf9b86dee5363111892bc65c050cca))

### Refactors

- **logs:** Expose timestamp field in UCS log-transformers ([#2584](https://github.com/juspay/connector-service/pull/2584)) ([`c0b21b7`](https://github.com/juspay/connector-service/commit/c0b21b7d4b08f5a57285bd36d41f53ff9fd93d0a))

**Full Changelog:** [`2026.10.23.0...2026.10.23.1`](https://github.com/juspay/connector-service/compare/2026.10.23.0...2026.10.23.1)

- - -

## 2026.10.23.0

### Features

- **connector:** Add Worldpay raft wallet payment method ([#2513](https://github.com/juspay/connector-service/pull/2513)) ([`e2a2a14`](https://github.com/juspay/connector-service/commit/e2a2a14a56fdde7e92af9d38bb89e13d6e2e83f7))
- **framework:** Support payment methods in follow-up payment flows ([#2536](https://github.com/juspay/connector-service/pull/2536)) ([`b5ba39e`](https://github.com/juspay/connector-service/commit/b5ba39e9760da1c0fa1868c7b8b33fd34ec8af20))

### Bug Fixes

- **framework:** Distil resolutions not first asks, and make a repeat comment blocking (grace/ only) ([#2576](https://github.com/juspay/connector-service/pull/2576)) ([`862c672`](https://github.com/juspay/connector-service/commit/862c672c817d7139e5e8c67dc8ac56b08010a874))

**Full Changelog:** [`2026.10.22.1...2026.10.23.0`](https://github.com/juspay/connector-service/compare/2026.10.22.1...2026.10.23.0)

- - -

## 2026.10.22.1

### Features

- **ci:** Add connectors in regression coverage ([#2457](https://github.com/juspay/connector-service/pull/2457)) ([`ffdb408`](https://github.com/juspay/connector-service/commit/ffdb40882084bfb6667bb334634c752eb8dbf6f2))
- **jpmorgan:** Add zero verification and verification sync ([#2530](https://github.com/juspay/connector-service/pull/2530)) ([`8410ae1`](https://github.com/juspay/connector-service/commit/8410ae125537e07fb571f39093be77d589bb0204))

### Bug Fixes

- **connector:** [WorldpayXML][Checkout] map issuer errors and allow optional return-code attributes ([#2524](https://github.com/juspay/connector-service/pull/2524)) ([`f5f291d`](https://github.com/juspay/connector-service/commit/f5f291d30859b6efbaab274114b55bc724a327fc))
- **logs:** Skip span lifecycle logs for transformed API logs ([#2528](https://github.com/juspay/connector-service/pull/2528)) ([`c7ec9f6`](https://github.com/juspay/connector-service/commit/c7ec9f60fb4f20d4de1b90d9977cc1442485a8d9))

**Full Changelog:** [`2026.10.22.0...2026.10.22.1`](https://github.com/juspay/connector-service/compare/2026.10.22.0...2026.10.22.1)

- - -

## 2026.10.22.0

### Features

- **connector:** [Stripe] implement dispute evidence submission and accept ([#2559](https://github.com/juspay/connector-service/pull/2559)) ([`c8624d7`](https://github.com/juspay/connector-service/commit/c8624d711bab7dad858232a44f7f999ad49bc14f))
- **risk:** Add RiskAssessmentData,DomainData for other services ([#2517](https://github.com/juspay/connector-service/pull/2517)) ([`f1b0c22`](https://github.com/juspay/connector-service/commit/f1b0c22bf7d3cc23f399dca03615c931f5ba457b))

### Bug Fixes

- **framework:** Guard rules for command hygiene, permission settings and the private-scenario bucket (grace/ only) ([#2565](https://github.com/juspay/connector-service/pull/2565)) ([`78ea881`](https://github.com/juspay/connector-service/commit/78ea88184a1bf8b4f83db6d2130fcb89f249dd18))

**Full Changelog:** [`2026.10.21.1...2026.10.22.0`](https://github.com/juspay/connector-service/compare/2026.10.21.1...2026.10.22.0)

- - -

## 2026.10.21.1

### Features

- **connector:** [JPMorgan] Update Access Token Flow ([#2533](https://github.com/juspay/connector-service/pull/2533)) ([`e19e837`](https://github.com/juspay/connector-service/commit/e19e837894051ec3240a15679d4cf87ddff2f278))

### Documentation

- Explain Prism webhooks and connector diagnostics ([#2546](https://github.com/juspay/connector-service/pull/2546)) ([`814b6ab`](https://github.com/juspay/connector-service/commit/814b6ab4a5fce7db94295d6ca16687cea1e4640a))

**Full Changelog:** [`2026.10.21.0...2026.10.21.1`](https://github.com/juspay/connector-service/compare/2026.10.21.0...2026.10.21.1)

- - -

## 2026.10.21.0

### Features

- **connector:** Add Worldpay raft IncrementalAuthorization flow ([#2504](https://github.com/juspay/connector-service/pull/2504)) ([`3478360`](https://github.com/juspay/connector-service/commit/347836001d2d22a66f6856b84f0334552c0e41da))

### Bug Fixes

- **framework:** Stop GRACE runs stalling on rm approval prompts (grace/ only) ([#2562](https://github.com/juspay/connector-service/pull/2562)) ([`c5058cb`](https://github.com/juspay/connector-service/commit/c5058cb1d95fc2eb234ad9a22dcb5690b7d1ac7c))

**Full Changelog:** [`2026.10.20.0...2026.10.21.0`](https://github.com/juspay/connector-service/compare/2026.10.20.0...2026.10.21.0)

- - -

## 2026.10.20.0

### Features

- **connector:** [Cybersource] guard the 3DS authorization outcome and make webhook status capture-aware ([#2516](https://github.com/juspay/connector-service/pull/2516)) ([`bf871e2`](https://github.com/juspay/connector-service/commit/bf871e2311f37274c6f95ab9cbbd24e039031682))
- **jpmorgan:** Support stored cardholder payments ([#2529](https://github.com/juspay/connector-service/pull/2529)) ([`ba06ea5`](https://github.com/juspay/connector-service/commit/ba06ea59420728d3c6bab87d813b833ce367100f))

**Full Changelog:** [`2026.10.19.0...2026.10.20.0`](https://github.com/juspay/connector-service/compare/2026.10.19.0...2026.10.20.0)

- - -

## 2026.10.19.0

### Features

- **connector:**
  - [Stripe] harden payment flows, 3DS and webhooks ([#2526](https://github.com/juspay/connector-service/pull/2526)) ([`66a63df`](https://github.com/juspay/connector-service/commit/66a63df330e22d5b60e01c4f66bec8fb9f9c9a9f))
  - [Nuvei] add 10 flows (Authorize, PSync, Capture, Void, Refund, RSync, ...) ([#2330](https://github.com/juspay/connector-service/pull/2330)) ([`526be1f`](https://github.com/juspay/connector-service/commit/526be1f19ad70bbe535556eba44087788d92c815))

### Bug Fixes

- **elavon_pg:** Include total in hosted sale ([#2541](https://github.com/juspay/connector-service/pull/2541)) ([`675e267`](https://github.com/juspay/connector-service/commit/675e26743d18aea954c72f2eece4be7677bd3493))
- **ucs:** Convert response amounts through connector amount types ([#2494](https://github.com/juspay/connector-service/pull/2494)) ([`d298463`](https://github.com/juspay/connector-service/commit/d298463e17181df244bd0067c28359cf7bd3e02a))
- **webhooks:** Expose preprocessing id in payment references ([#2432](https://github.com/juspay/connector-service/pull/2432)) ([`95f16a0`](https://github.com/juspay/connector-service/commit/95f16a06769fb66851e2d04188484f130d7f3c4f))

**Full Changelog:** [`2026.10.16.2...2026.10.19.0`](https://github.com/juspay/connector-service/compare/2026.10.16.2...2026.10.19.0)

- - -

## 2026.10.16.2

### Bug Fixes

- **connector:** [Revolv3] Update error details population logic ([#2544](https://github.com/juspay/connector-service/pull/2544)) ([`3232383`](https://github.com/juspay/connector-service/commit/323238355078fea28a241ef338bd2c24f421ac0a))
- **framework:** Log connector HTTP transport error causes ([#2537](https://github.com/juspay/connector-service/pull/2537)) ([`014960c`](https://github.com/juspay/connector-service/commit/014960c979e18e522c2653498a2efb73bc79a318))

**Full Changelog:** [`2026.10.16.1...2026.10.16.2`](https://github.com/juspay/connector-service/compare/2026.10.16.1...2026.10.16.2)

- - -

## 2026.10.16.1

### Features

- **connector:** [PayHere] add Refund and RSync flows ([#2525](https://github.com/juspay/connector-service/pull/2525)) ([`0c2ca20`](https://github.com/juspay/connector-service/commit/0c2ca20a2d4dc8965017f02260e207e249d920ea))

### Bug Fixes

- **connector:**
  - Close six UCS shadow-diff parity gaps ([#2506](https://github.com/juspay/connector-service/pull/2506)) ([`1cf6e07`](https://github.com/juspay/connector-service/commit/1cf6e07f146d0ab9b4442527cecd1b276bc10466))
  - [Nexixpay] use payment_id for the order id, matching Direct ([#2520](https://github.com/juspay/connector-service/pull/2520)) ([`19a6821`](https://github.com/juspay/connector-service/commit/19a682170e7f33479ad04d605c61f413c043ad00))
  - [tsys_transit] remove raw request and response XML logging ([#2542](https://github.com/juspay/connector-service/pull/2542)) ([`e94e352`](https://github.com/juspay/connector-service/commit/e94e3527a5f0c4e735a57bd0be2f1a82a7c31dc9))

### Build System / Dependencies

- **docker:** Install sccache from its lockfile ([#2543](https://github.com/juspay/connector-service/pull/2543)) ([`e7626f5`](https://github.com/juspay/connector-service/commit/e7626f5c46fac4d146b93726b5a18c044de84935))

**Full Changelog:** [`2026.10.16.0...2026.10.16.1`](https://github.com/juspay/connector-service/compare/2026.10.16.0...2026.10.16.1)

- - -

## 2026.10.16.0

### Features

- **connector:** Handle different pos flag for raft cit and mit ([#2476](https://github.com/juspay/connector-service/pull/2476)) ([`6a4b09b`](https://github.com/juspay/connector-service/commit/6a4b09bf2551defe9f8b315f206d12dcea0abe24))

**Full Changelog:** [`2026.10.15.0...2026.10.16.0`](https://github.com/juspay/connector-service/compare/2026.10.15.0...2026.10.16.0)

- - -

## 2026.10.15.0

### Features

- **connector:**
  - [Authorizedotnet] close 13 field and behaviour gaps across six flows ([#2515](https://github.com/juspay/connector-service/pull/2515)) ([`9c51e83`](https://github.com/juspay/connector-service/commit/9c51e8390f7aafeb69b24f4f39fccf437a6727d2))
  - APPLEPAY_APM Addition for Travelhub ([#2470](https://github.com/juspay/connector-service/pull/2470)) ([`b8993a3`](https://github.com/juspay/connector-service/commit/b8993a3a58f586a3ec5b8e350731dae7e632d89b))

### Bug Fixes

- **PROTO:** Add connector PMT aliases ([#2410](https://github.com/juspay/connector-service/pull/2410)) ([`250638e`](https://github.com/juspay/connector-service/commit/250638e725214548352fdf18d8d00e2d0ade23f7))
- **connector:** [Ppro] verify webhook via HMAC-SHA256 and add raw connector status ([#2435](https://github.com/juspay/connector-service/pull/2435)) ([`d01b9a4`](https://github.com/juspay/connector-service/commit/d01b9a4278bf5b1f4b381aaf2341f89bfa3144bc))
- **fiuu:** Migrate to fiuu.com and align API handling ([#2507](https://github.com/juspay/connector-service/pull/2507)) ([`0b68390`](https://github.com/juspay/connector-service/commit/0b683908c613fbce5ac201ca625291818d2c8684))

**Full Changelog:** [`2026.10.14.0...2026.10.15.0`](https://github.com/juspay/connector-service/compare/2026.10.14.0...2026.10.15.0)

- - -

## 2026.10.14.0

### Features

- **connector:** [PLAID] add eligibility for plaid get_balance ([#2475](https://github.com/juspay/connector-service/pull/2475)) ([`5beabfb`](https://github.com/juspay/connector-service/commit/5beabfb324cd6929f7638271b4d6c64680ff3e19))

### Bug Fixes

- **connector:** Mask auth credentials in request headers ([#2503](https://github.com/juspay/connector-service/pull/2503)) ([`6b6ce41`](https://github.com/juspay/connector-service/commit/6b6ce4167d8f4efd55e057a6414ef7ce4653cf55))
- **elavon_pg:** Capture on accounts without EPG partial-capture support ([#2493](https://github.com/juspay/connector-service/pull/2493)) ([`91d92ee`](https://github.com/juspay/connector-service/commit/91d92ee97fadb99ead776bee7b921e9d0d83a100))

### Performance

- **framework:** Cut GRACE run cost 45% and wall time 34% (grace/ only) ([#2477](https://github.com/juspay/connector-service/pull/2477)) ([`07b381b`](https://github.com/juspay/connector-service/commit/07b381b8f4c100857ba16cae46d251c8b6c2a4ca))

**Full Changelog:** [`2026.10.12.1...2026.10.14.0`](https://github.com/juspay/connector-service/compare/2026.10.12.1...2026.10.14.0)

- - -

## 2026.10.12.1

### Features

- **connector:** Add avs check for worldpay raft authorize ([#2488](https://github.com/juspay/connector-service/pull/2488)) ([`8eaddb0`](https://github.com/juspay/connector-service/commit/8eaddb0b85e6879c8930d613a0eef29472f05e0b))

### Bug Fixes

- **stripe:** Forward external 3DS authentication data ([#2501](https://github.com/juspay/connector-service/pull/2501)) ([`9d8050b`](https://github.com/juspay/connector-service/commit/9d8050b2345adcda6e64a542c27e274cafad0fff))

**Full Changelog:** [`2026.10.12.0...2026.10.12.1`](https://github.com/juspay/connector-service/compare/2026.10.12.0...2026.10.12.1)

- - -


## 2026.10.09.1

### Features

- **connector:**
  - Worldpay raft Card with No cvc & void implementation ([#2408](https://github.com/juspay/connector-service/pull/2408)) ([`e84cc2e`](https://github.com/juspay/connector-service/commit/e84cc2ee7206dcfafff0b727aee3403e67cd6282))
  - [Authorizedotnet] add Google Pay and Apple Pay via opaqueData ([#2479](https://github.com/juspay/connector-service/pull/2479)) ([`e28e4e2`](https://github.com/juspay/connector-service/commit/e28e4e2d9b478241ced4359d4acf99851a5c36b7))
  - Add JPMorgan merchant-decrypted wallet payments ([#2462](https://github.com/juspay/connector-service/pull/2462)) ([`49e2d01`](https://github.com/juspay/connector-service/commit/49e2d01c2eeb259f2fcd0a82b6ded46d87c7d889))

### Bug Fixes

- **connector:** [Fiuu] log response shape when PSync response fails to parse ([#2483](https://github.com/juspay/connector-service/pull/2483)) ([`d4e7e1c`](https://github.com/juspay/connector-service/commit/d4e7e1cc8d18970099b34a36fc9d5f43a2b72f55))

**Full Changelog:** [`2026.10.09.0...2026.10.09.1`](https://github.com/juspay/connector-service/compare/2026.10.09.0...2026.10.09.1)

- - -

## 2026.10.09.0

### Features

- **framework:** Add avs check flag support ([#2478](https://github.com/juspay/connector-service/pull/2478)) ([`e45d358`](https://github.com/juspay/connector-service/commit/e45d35830516deb288d75cd9d56a3baffb130e94))

### Bug Fixes

- **framework:** Retry on a fresh client after stale-pool connection-closed error ([#2424](https://github.com/juspay/connector-service/pull/2424)) ([`7cefa03`](https://github.com/juspay/connector-service/commit/7cefa03380ae0cf2f1b5e1bf496a22765a538570))
- **revolv3:** Forward device manufacturer identifier for Apple Pay MIT payments ([#2473](https://github.com/juspay/connector-service/pull/2473)) ([`f7cc541`](https://github.com/juspay/connector-service/commit/f7cc54110dd0bb18bbb990e8ee01c5173f1ee7af))

**Full Changelog:** [`2026.10.08.1...2026.10.09.0`](https://github.com/juspay/connector-service/compare/2026.10.08.1...2026.10.09.0)

- - -

## 2026.10.08.1

### Features

- **framework:** Add subscription type if mit category ([#2461](https://github.com/juspay/connector-service/pull/2461)) ([`16ef7ab`](https://github.com/juspay/connector-service/commit/16ef7abb7efc7b042ce4299a7848e2f5064b37a9))
- **twoc_twop_paco:** Send billing state in authorize requests ([#2448](https://github.com/juspay/connector-service/pull/2448)) ([`67e851c`](https://github.com/juspay/connector-service/commit/67e851c497ac43c72f01fac89a8e9b94b958ffa0))
- MTI change transforms for Travelhub ([#2468](https://github.com/juspay/connector-service/pull/2468)) ([`7fd50fc`](https://github.com/juspay/connector-service/commit/7fd50fce2cb74eb5797b1e94d34de369ab20046f))

### Bug Fixes

- **connector:** [Stripe] accept a split refund with no charge id and keep the split options ([#2442](https://github.com/juspay/connector-service/pull/2442)) ([`f99223d`](https://github.com/juspay/connector-service/commit/f99223d25f620c380c2b2c644bca443ec49ebe17))

**Full Changelog:** [`2026.10.08.0...2026.10.08.1`](https://github.com/juspay/connector-service/compare/2026.10.08.0...2026.10.08.1)

- - -

## 2026.10.08.0

### Features

- **framework:** Log reference_id on every request, unmask PM headers ([#2459](https://github.com/juspay/connector-service/pull/2459)) ([`5f12e86`](https://github.com/juspay/connector-service/commit/5f12e869c680ed9f4993d93a48a15b902d2b90ec))
- **payouts:** Support Nuvei external vault proxy transfers ([#2452](https://github.com/juspay/connector-service/pull/2452)) ([`b6af9c8`](https://github.com/juspay/connector-service/commit/b6af9c8269f7bdf4855f15ba106cd89fa84378ee))

### Refactors

- **domain:** Remove legacy amount mirrors ([#2450](https://github.com/juspay/connector-service/pull/2450)) ([`ccb4dcd`](https://github.com/juspay/connector-service/commit/ccb4dcd96dde1b39b79d661cfc64c77dd203ed27))

**Full Changelog:** [`2026.10.07.2...2026.10.08.0`](https://github.com/juspay/connector-service/compare/2026.10.07.2...2026.10.08.0)

- - -

## 2026.10.07.2

### Features

- **payments:** Support a vault-aliased card with a network transaction ID on the repeat payment flow ([#2434](https://github.com/juspay/connector-service/pull/2434)) ([`0cccbfc`](https://github.com/juspay/connector-service/commit/0cccbfca76cb349dff3790b09858592f25c115cc))

### Bug Fixes

- **connector:** [dLocal] Populate connector_mandate_id for setup mandate flow ([#2458](https://github.com/juspay/connector-service/pull/2458)) ([`78ef96c`](https://github.com/juspay/connector-service/commit/78ef96c5d4f091b8c0a7902e78813e552cc9dc4e))

**Full Changelog:** [`2026.10.07.1...2026.10.07.2`](https://github.com/juspay/connector-service/compare/2026.10.07.1...2026.10.07.2)

- - -

## 2026.10.07.1

### Features

- **ci:** Add connectors in regression coverage ([#2371](https://github.com/juspay/connector-service/pull/2371)) ([`bf69926`](https://github.com/juspay/connector-service/commit/bf699265881d6a6fec0a62eb97e5f8fd98c6a8a6))
- **framework:** Support 3DS 2.3.1 SPC trans_status `S` ([#2438](https://github.com/juspay/connector-service/pull/2438)) ([`02e84b8`](https://github.com/juspay/connector-service/commit/02e84b8bd7544cacad3486cc927d1bb4cece1eda))

### Bug Fixes

- **connector:** [Stripe] match hyperswitch's moto flag on telephone orders ([#2455](https://github.com/juspay/connector-service/pull/2455)) ([`942b9b9`](https://github.com/juspay/connector-service/commit/942b9b9964db3552081a6afe7900745dcb6fd8c5))

**Full Changelog:** [`2026.10.07.0...2026.10.07.1`](https://github.com/juspay/connector-service/compare/2026.10.07.0...2026.10.07.1)

- - -

## 2026.10.07.0

### Features

- **connector:** [Mifinity] implement PayoutTransfer for mifinity ([#2231](https://github.com/juspay/connector-service/pull/2231)) ([`8e1fee7`](https://github.com/juspay/connector-service/commit/8e1fee7e3a240b1d28aebdc9815c9d802b1468bf))

### Bug Fixes

- **connector:**
  - Close five UCS shadow-parity gaps found in prod ([#2447](https://github.com/juspay/connector-service/pull/2447)) ([`22c3e5e`](https://github.com/juspay/connector-service/commit/22c3e5ed73a78f68c2b7324a2fb4633a71d90bac))
  - [Zift] Handle void transactions in Zift payment sync ([#2453](https://github.com/juspay/connector-service/pull/2453)) ([`a4fe72e`](https://github.com/juspay/connector-service/commit/a4fe72efd1be05311e404a6c1eabb827e5c7a34b))

**Full Changelog:** [`2026.10.06.0...2026.10.07.0`](https://github.com/juspay/connector-service/compare/2026.10.06.0...2026.10.07.0)

- - -

## 2026.10.06.0

### Features

- **connector:** Fiserv Commerce Hub applepay, googlepay decrypted flow ([#2344](https://github.com/juspay/connector-service/pull/2344)) ([`2bcf629`](https://github.com/juspay/connector-service/commit/2bcf62930937bca835f8a329ec497db7570d1024))

### Bug Fixes

- **ci:** Resolve Rust 1.99 workspace clippy failures ([#2436](https://github.com/juspay/connector-service/pull/2436)) ([`c2f6542`](https://github.com/juspay/connector-service/commit/c2f654218dedf899925dc801c1d675dffea3cfed))
- **connector:**
  - [Datatrans] enroll Google Pay aliases as card-on-file and thread COF id through CIT/MIT ([#2415](https://github.com/juspay/connector-service/pull/2415)) ([`3bbe0bf`](https://github.com/juspay/connector-service/commit/3bbe0bfb205a83e7a314eb4680cd92ef2fc8d453))
  - [Ilixium] point production at the live host and platform path ([#2444](https://github.com/juspay/connector-service/pull/2444)) ([`244f46d`](https://github.com/juspay/connector-service/commit/244f46d3f6309ffc04cb94852e7f68aafed00766))
- **framework:** Forward original_payment_authorized_amount into PaymentFlowData for RepeatPayment ([#2437](https://github.com/juspay/connector-service/pull/2437)) ([`480e33c`](https://github.com/juspay/connector-service/commit/480e33c0e14ecf3f8519c829a834f6eef372ea86))

### Miscellaneous Tasks

- **deja:** Pin deja at the moved-arguments serve; answer id and clock misses ([#2414](https://github.com/juspay/connector-service/pull/2414)) ([`a43291a`](https://github.com/juspay/connector-service/commit/a43291a62953fabc8862824cd093fc9e2092122b))

**Full Changelog:** [`2026.10.05.1...2026.10.06.0`](https://github.com/juspay/connector-service/compare/2026.10.05.1...2026.10.06.0)

- - -

## 2026.10.05.1

### Bug Fixes

- **connector:** [Truelayer] Add payout benificiary reference validation ([#2420](https://github.com/juspay/connector-service/pull/2420)) ([`b0a0ba0`](https://github.com/juspay/connector-service/commit/b0a0ba078bc1597f5f4eefb4eb8de9528afe95b3))

**Full Changelog:** [`2026.10.05.0...2026.10.05.1`](https://github.com/juspay/connector-service/compare/2026.10.05.0...2026.10.05.1)

- - -

## 2026.10.05.0

### Features

- **connector:** Payout support in stripe ([#1227](https://github.com/juspay/connector-service/pull/1227)) ([`97fb677`](https://github.com/juspay/connector-service/commit/97fb677ed460601eb251eb777cd8e614755bdcfa))

**Full Changelog:** [`2026.10.01.0...2026.10.05.0`](https://github.com/juspay/connector-service/compare/2026.10.01.0...2026.10.05.0)

- - -

## 2026.10.01.0

### Features

- **vault:** Thread optional egress proxy_url into HyperswitchVault injector calls ([#1995](https://github.com/juspay/connector-service/pull/1995)) ([`5cfd8c2`](https://github.com/juspay/connector-service/commit/5cfd8c24b2aaae5f150f4f9d27008c281c2fe2ae))

### Bug Fixes

- **adyen:** Align webhook parsing with hyperswitch ([#2380](https://github.com/juspay/connector-service/pull/2380)) ([`adfc349`](https://github.com/juspay/connector-service/commit/adfc349a588c114579629d34df62b0bb16eaa578))

### Miscellaneous Tasks

- **grace:** Add deja-art label only on READY GRACE PRs ([#2426](https://github.com/juspay/connector-service/pull/2426)) ([`ba433f3`](https://github.com/juspay/connector-service/commit/ba433f3f90d077dab2de87ed724d2e081d9aec62))

### Build System / Dependencies

- Fix the arm64 GHCR image build (codegen units, scoped chef cook, tag-only publish) ([#2360](https://github.com/juspay/connector-service/pull/2360)) ([`c4e7fb1`](https://github.com/juspay/connector-service/commit/c4e7fb19c1e6cb1e0411fd4d492e40e92f9a5c9d))

**Full Changelog:** [`2026.09.30.2...2026.10.01.0`](https://github.com/juspay/connector-service/compare/2026.09.30.2...2026.10.01.0)

- - -

## 2026.09.30.2

### Features

- **connector:** [Stripe] port error_on_requires_action and dispute RDR details ([#2392](https://github.com/juspay/connector-service/pull/2392)) ([`32452be`](https://github.com/juspay/connector-service/commit/32452be72bcd53e0b8d0af4ef32dd9fd0a0f2478))
- **grace:** Techspec-driven grpcurl test agent, curl E2E, doubled rework caps ([#2422](https://github.com/juspay/connector-service/pull/2422)) ([`6cd99c6`](https://github.com/juspay/connector-service/commit/6cd99c6c667556f74ea18d17b1d840283b400024))

**Full Changelog:** [`2026.09.30.1...2026.09.30.2`](https://github.com/juspay/connector-service/compare/2026.09.30.1...2026.09.30.2)

- - -

## 2026.09.30.1

### Features

- **config:** Split raw and typed connector data flags ([#2386](https://github.com/juspay/connector-service/pull/2386)) ([`77ee0e3`](https://github.com/juspay/connector-service/commit/77ee0e39ee764321852eea6e5b095995db48ebe9))
- **connector:** Add payout flows to gigadat ([#1181](https://github.com/juspay/connector-service/pull/1181)) ([`0afc343`](https://github.com/juspay/connector-service/commit/0afc34339671794d464298871bb3b4a7cbce601e))
- Add raw_connector_status for Tamara ([#2387](https://github.com/juspay/connector-service/pull/2387)) ([`7a4c83a`](https://github.com/juspay/connector-service/commit/7a4c83a35c0c4050e8b67a7c96e4b85b6cc4140d))

### Bug Fixes

- **connectors:** [Adyen] shopperInteraction MOTO, [Stripe] wallet billing details ([#2404](https://github.com/juspay/connector-service/pull/2404)) ([`91d3327`](https://github.com/juspay/connector-service/commit/91d33279571c96eaa0adb45241df7ffed3a9cc4a))
- **qwikcilver:** Retain wallet details in eligibility ([#2421](https://github.com/juspay/connector-service/pull/2421)) ([`6170d62`](https://github.com/juspay/connector-service/commit/6170d62f18ebb042acd17945ea799421d61e99e6))

**Full Changelog:** [`2026.09.30.0...2026.09.30.1`](https://github.com/juspay/connector-service/compare/2026.09.30.0...2026.09.30.1)

- - -

## 2026.09.30.0

### Bug Fixes

- **core:** Use Unspecified for placeholder attempt status ([#2375](https://github.com/juspay/connector-service/pull/2375)) ([`91f64db`](https://github.com/juspay/connector-service/commit/91f64db533ad06eda61435a83bec608a44abaeb3))
- **data:** Close the GlobalpaymentsRealex array in integration-source-links.json ([#2381](https://github.com/juspay/connector-service/pull/2381)) ([`d7847f9`](https://github.com/juspay/connector-service/commit/d7847f93c82109d24fc5fbf2dcd5f3704af9e8e4))
- **domain_types:** Convert non-US/CA state names to subdivision codes ([#2374](https://github.com/juspay/connector-service/pull/2374)) ([`393a0ad`](https://github.com/juspay/connector-service/commit/393a0addf28176a70331599f0c9f8eca08e0b7e7))
- **framework:** Give UCS internal-processing latency its own histogram buckets ([#2383](https://github.com/juspay/connector-service/pull/2383)) ([`8ca6d78`](https://github.com/juspay/connector-service/commit/8ca6d78975fe15f40f178625d0de25735ec5c4b3))

### Documentation

- **grace:** Update FRM, integrity, and authenticator rules ([#2399](https://github.com/juspay/connector-service/pull/2399)) ([`0033e47`](https://github.com/juspay/connector-service/commit/0033e47e5f6395b3efdd95cd27b90f5476e919d0))

### Revert

- **grace:**
  - Roll back #2332 and #2366 prose, keep the enforcement gate and close two holes in it ([#2401](https://github.com/juspay/connector-service/pull/2401)) ([`636364b`](https://github.com/juspay/connector-service/commit/636364bcc2ba0ad2bbe8f188bac9ce3da5e5147a))
  - Drop the Payments/Refunds/Mandates flow groups, keep the gate ([#2406](https://github.com/juspay/connector-service/pull/2406)) ([`3f96f17`](https://github.com/juspay/connector-service/commit/3f96f17720baa5a3d056df65ba02ece7724543df))

**Full Changelog:** [`2026.09.29.2...2026.09.30.0`](https://github.com/juspay/connector-service/compare/2026.09.29.2...2026.09.30.0)

- - -

## 2026.09.29.2

### Features

- **connector:** Add support for santander ted banktransfer payouts ([#2337](https://github.com/juspay/connector-service/pull/2337)) ([`a9f7681`](https://github.com/juspay/connector-service/commit/a9f76818d705f21aff639383a461ae5f272cb1b0))

### Bug Fixes

- **connector:** [Trustly] map each bank to its own BankNames variant ([#2389](https://github.com/juspay/connector-service/pull/2389)) ([`636462a`](https://github.com/juspay/connector-service/commit/636462ae8a17841cef63b86ae048863f3b351b95))
- **connectors:** [Adyen] card SetupMandate shopperName, [Stripe] wallet-token address gate ([#2385](https://github.com/juspay/connector-service/pull/2385)) ([`52fa84d`](https://github.com/juspay/connector-service/commit/52fa84d4e97825da99382d20f92321b3fccdefd9))
- **grpc:** Return connector HTTP errors in flow responses ([#1480](https://github.com/juspay/connector-service/pull/1480)) ([`19d02b8`](https://github.com/juspay/connector-service/commit/19d02b8dad4937e95d1401ff1de801c7bb733254))

**Full Changelog:** [`2026.09.29.1...2026.09.29.2`](https://github.com/juspay/connector-service/compare/2026.09.29.1...2026.09.29.2)

- - -

## 2026.09.29.1

### Features

- **connector:** [Trustly] Implement returning user journey for Trustly ([#2373](https://github.com/juspay/connector-service/pull/2373)) ([`50c2058`](https://github.com/juspay/connector-service/commit/50c20584fbfad9598ba96fd5d85e9d7ae235bcfb))

**Full Changelog:** [`2026.09.29.0...2026.09.29.1`](https://github.com/juspay/connector-service/compare/2026.09.29.0...2026.09.29.1)

- - -

## 2026.09.29.0

### Bug Fixes

- **ci:** Stop shadowing reserved GITHUB_WORKFLOW_REF env var in hotfix-branch check ([#2377](https://github.com/juspay/connector-service/pull/2377)) ([`e8eab21`](https://github.com/juspay/connector-service/commit/e8eab21f61028bde45c63c46d5d8dd4014e34b53))

### Miscellaneous Tasks

- **framework:** Group codegen by category, make a full sweep the only verdict, document HS integration ([#2378](https://github.com/juspay/connector-service/pull/2378)) ([`2ae7ae5`](https://github.com/juspay/connector-service/commit/2ae7ae53c5fd7a4d310eec83e9256a7d6cfea43e))

**Full Changelog:** [`2026.09.28.1...2026.09.29.0`](https://github.com/juspay/connector-service/compare/2026.09.28.1...2026.09.29.0)

- - -

## 2026.09.28.1

### Bug Fixes

- **connectors:** Align production shadow parity ([#2372](https://github.com/juspay/connector-service/pull/2372)) ([`e2eebec`](https://github.com/juspay/connector-service/commit/e2eebec883ce35db623417260cca5ba7ef53fc76))

**Full Changelog:** [`2026.09.28.0...2026.09.28.1`](https://github.com/juspay/connector-service/compare/2026.09.28.0...2026.09.28.1)

- - -

## 2026.09.28.0

### Miscellaneous Tasks

- Add blog post on how we used low-level design while building Prism ([#2369](https://github.com/juspay/connector-service/pull/2369)) ([`ad38db1`](https://github.com/juspay/connector-service/commit/ad38db1fdbcd17181c3632dd2bf25d4a275208f6))

**Full Changelog:** [`2026.09.25.1...2026.09.28.0`](https://github.com/juspay/connector-service/compare/2026.09.25.1...2026.09.28.0)

- - -

## 2026.09.25.1

### Documentation

- Wallet token decryption diagrams and an Apple Pay / Google Pay explainer ([#2368](https://github.com/juspay/connector-service/pull/2368)) ([`301397f`](https://github.com/juspay/connector-service/commit/301397f14507cb68bdcd026e02a661d66feec9dc))

**Full Changelog:** [`2026.09.25.0...2026.09.25.1`](https://github.com/juspay/connector-service/compare/2026.09.25.0...2026.09.25.1)

- - -

## 2026.09.25.0

### Bug Fixes

- **connector:** [Kount] Remove from payment ConnectorEnum; register only as FRM connector with superposition URL support ([#2359](https://github.com/juspay/connector-service/pull/2359)) ([`58cd39e`](https://github.com/juspay/connector-service/commit/58cd39ee863f87fd9a16e73fb13cc93a3446b9fa))

**Full Changelog:** [`2026.09.24.2...2026.09.25.0`](https://github.com/juspay/connector-service/compare/2026.09.24.2...2026.09.25.0)

- - -

## 2026.09.24.2

### Features

- **connector:** [Revolv3] MITs for Applepay and Googlepay using Decrypted payload + NTID ([#2338](https://github.com/juspay/connector-service/pull/2338)) ([`dae1117`](https://github.com/juspay/connector-service/commit/dae11170329b3fd54ea6369a75beeaf07cdb2993))

### Bug Fixes

- **ci:** Remove truelayer, trustly from alpha connector ([#2365](https://github.com/juspay/connector-service/pull/2365)) ([`075dfb0`](https://github.com/juspay/connector-service/commit/075dfb01486eb2687375b15de13bac9b51843b57))

### Miscellaneous Tasks

- **grace:** Context economy — batch independent lookups, stop re-reading, and report what a run costs ([#2366](https://github.com/juspay/connector-service/pull/2366)) ([`54d0ac4`](https://github.com/juspay/connector-service/commit/54d0ac42388fefa6d652744441b2d27ffcde5914))

**Full Changelog:** [`2026.09.24.1...2026.09.24.2`](https://github.com/juspay/connector-service/compare/2026.09.24.1...2026.09.24.2)

- - -

## 2026.09.24.1

### Bug Fixes

- **framework:** Use enum for Card, Funding Source, Country ([#2363](https://github.com/juspay/connector-service/pull/2363)) ([`4be446d`](https://github.com/juspay/connector-service/commit/4be446daa3f7de97113beed5f6e7d6192e301fb1))

**Full Changelog:** [`2026.09.24.0...2026.09.24.1`](https://github.com/juspay/connector-service/compare/2026.09.24.0...2026.09.24.1)

- - -

## 2026.09.24.0

### Bug Fixes

- **logs:** Record golden-line response fields on the span that declares them ([#2355](https://github.com/juspay/connector-service/pull/2355)) ([`f59af68`](https://github.com/juspay/connector-service/commit/f59af68d9bddfccc8a1968845c06c916cd65117e))

**Full Changelog:** [`2026.09.23.2...2026.09.24.0`](https://github.com/juspay/connector-service/compare/2026.09.23.2...2026.09.24.0)

- - -

## 2026.09.23.2

### Bug Fixes

- **KOUNT:** Added new fields to send to KOUNT ([#2152](https://github.com/juspay/connector-service/pull/2152)) ([`17ea7a6`](https://github.com/juspay/connector-service/commit/17ea7a64e50ee32cb70b1d4612752405532800ab))
- **adyen:** Map successful AUTHORISATION webhook to PaymentIntentSuccess ([#2354](https://github.com/juspay/connector-service/pull/2354)) ([`edf2731`](https://github.com/juspay/connector-service/commit/edf2731645469a899ec8e269ab0c903508ff9c0e))
- **connector:** [Adyen] scope Cancelled to Failure only for FRAUD-CANCELLED ([#2335](https://github.com/juspay/connector-service/pull/2335)) ([`88b9062`](https://github.com/juspay/connector-service/commit/88b90622709efbddf904c9e57dcb68363140aa43))
- **cybersource:** Derive commerceIndicator for externally authenticated payments ([#2351](https://github.com/juspay/connector-service/pull/2351)) ([`403c4ab`](https://github.com/juspay/connector-service/commit/403c4ab60632a521018db427e34f80c9c0dd560c))

**Full Changelog:** [`2026.09.23.1...2026.09.23.2`](https://github.com/juspay/connector-service/compare/2026.09.23.1...2026.09.23.2)

- - -

## 2026.09.23.1

### Features

- **connector:** Checkout webhook, applePay, googlePay enhancement ([#2315](https://github.com/juspay/connector-service/pull/2315)) ([`7087d02`](https://github.com/juspay/connector-service/commit/7087d02d6a6e8d318fbe09c09f94d99ff4227753))

**Full Changelog:** [`2026.09.23.0...2026.09.23.1`](https://github.com/juspay/connector-service/compare/2026.09.23.0...2026.09.23.1)

- - -

## 2026.09.23.0

### Bug Fixes

- **grpc-server:** Resolve secondary connector families in card-carrying payment-method arms ([#2346](https://github.com/juspay/connector-service/pull/2346)) ([`468e0a6`](https://github.com/juspay/connector-service/commit/468e0a60dddfe616b9e37242085bc54a6b606992))

**Full Changelog:** [`2026.09.22.1...2026.09.23.0`](https://github.com/juspay/connector-service/compare/2026.09.22.1...2026.09.23.0)

- - -

## 2026.09.22.1

### Bug Fixes

- **connectors:** [tsys_transit] add integrity checks, map the amount captured and fix psync status handling ([#2270](https://github.com/juspay/connector-service/pull/2270)) ([`e9d3b3d`](https://github.com/juspay/connector-service/commit/e9d3b3d6d19abe1c568b70e20f7259beba41f402))

**Full Changelog:** [`2026.09.22.0...2026.09.22.1`](https://github.com/juspay/connector-service/compare/2026.09.22.0...2026.09.22.1)

- - -

## 2026.09.22.0

### Bug Fixes

- **connector:** [Gotyme] Serialize bank names in camelCase ([#2342](https://github.com/juspay/connector-service/pull/2342)) ([`7cb0f5d`](https://github.com/juspay/connector-service/commit/7cb0f5dba18f66cf79e8674c241595d9e1b361d3))
- **deps:** Upgrade reqwest to 0.12 so the connection-closed retry fires ([#2336](https://github.com/juspay/connector-service/pull/2336)) ([`76c2fd3`](https://github.com/juspay/connector-service/commit/76c2fd3e5ac12b861f67e11636c0485ed0dd6a60))

### Miscellaneous Tasks

- **connector:** Add TwocTwopPaco VerifyRedirectResponse stub ([#2343](https://github.com/juspay/connector-service/pull/2343)) ([`1eb3769`](https://github.com/juspay/connector-service/commit/1eb376991fe78a673f4a56e7b392ca148cee7352))

**Full Changelog:** [`2026.09.21.3...2026.09.22.0`](https://github.com/juspay/connector-service/compare/2026.09.21.3...2026.09.22.0)

- - -

## 2026.09.21.3

### Bug Fixes

- **stripe:** Stop dropping billing, shipping, browser info and L2/L3 on wallet tokens ([#2328](https://github.com/juspay/connector-service/pull/2328)) ([`7f72f5c`](https://github.com/juspay/connector-service/commit/7f72f5c614d4e0d4d0bb7a51f8b2d5bea2a508db))

**Full Changelog:** [`2026.09.21.2...2026.09.21.3`](https://github.com/juspay/connector-service/compare/2026.09.21.2...2026.09.21.3)

- - -

## 2026.09.21.2

### Features

- **connector:**
  - [PayNearMe] add SetupMandate, RepeatPayment and CreateOrder standing orders; refuse Apple Pay and Google Pay ([#2295](https://github.com/juspay/connector-service/pull/2295)) ([`147f435`](https://github.com/juspay/connector-service/commit/147f435ade86cce72bec63ce51cfe725ebb25714))
  - Add GlobalpaymentsRealex card flows (Authorize, PSync, Capture, Void, Refund, RSync) and merchant-driven 3DS2 ([#2204](https://github.com/juspay/connector-service/pull/2204)) ([`b63cfcf`](https://github.com/juspay/connector-service/commit/b63cfcfd8312806c86d17ea362d82218c5d5ea60))
- **grace:** Alpha connectors without credentials, operator-supplied creds, and less run rework ([#2332](https://github.com/juspay/connector-service/pull/2332)) ([`a602f88`](https://github.com/juspay/connector-service/commit/a602f88529188dadebcc8c2801a7cbf6a0a98b85))

**Full Changelog:** [`2026.09.21.1...2026.09.21.2`](https://github.com/juspay/connector-service/compare/2026.09.21.1...2026.09.21.2)

- - -

## 2026.09.21.1

### Features

- **connector:**
  - [Shift4] recurring payments for card, Apple Pay and Google Pay ([#2303](https://github.com/juspay/connector-service/pull/2303)) ([`5090404`](https://github.com/juspay/connector-service/commit/50904048e10a8ee3312d0b65713fa72e9e770cae))
  - [D24] add LocalBankTransfer support to Authorize ([#2294](https://github.com/juspay/connector-service/pull/2294)) ([`528e35f`](https://github.com/juspay/connector-service/commit/528e35f36127ce0098b086b964330b188d6bec2b))
  - [Revolv3] Implement Applepay and Googlepay - pre decrypt flows ([#2285](https://github.com/juspay/connector-service/pull/2285)) ([`4018625`](https://github.com/juspay/connector-service/commit/401862581959509b5546afd005dd084960f4cc1e))

### Bug Fixes

- **grpc-server:** Enable http2 keepalive so half-open client connections are dropped, not held ([#2313](https://github.com/juspay/connector-service/pull/2313)) ([`7078692`](https://github.com/juspay/connector-service/commit/7078692a976d8a32abad4c0b590c544768510312))

**Full Changelog:** [`2026.09.21.0...2026.09.21.1`](https://github.com/juspay/connector-service/compare/2026.09.21.0...2026.09.21.1)

- - -

## 2026.09.21.0

### Features

- Add generated connector sanity layer ([#2287](https://github.com/juspay/connector-service/pull/2287)) ([`98b7db5`](https://github.com/juspay/connector-service/commit/98b7db52374bcfd77e8acd71ae36be939672d6d5))

### Bug Fixes

- **proto:** Make deprecated fields optional ([#2329](https://github.com/juspay/connector-service/pull/2329)) ([`4ce7ddc`](https://github.com/juspay/connector-service/commit/4ce7ddc81f509e4fda46b93cb8d310c7a6a74680))
- Gate raw and typed connector data ([#2333](https://github.com/juspay/connector-service/pull/2333)) ([`293d643`](https://github.com/juspay/connector-service/commit/293d6430a2611bef83a33ee356d1580418431602))

**Full Changelog:** [`2026.09.18.1...2026.09.21.0`](https://github.com/juspay/connector-service/compare/2026.09.18.1...2026.09.21.0)

- - -

## 2026.09.18.1

### Bug Fixes

- **deutschebank:** Make creditor BIC optional and source payee name from payout_method_data ([#2318](https://github.com/juspay/connector-service/pull/2318)) ([`b82031b`](https://github.com/juspay/connector-service/commit/b82031b50d8fa1bdd8e5752205abf71769250ae7))
- **proto:** SetupRecurring drops capture_method and network_txn_link_id ([#2327](https://github.com/juspay/connector-service/pull/2327)) ([`7bdd9f3`](https://github.com/juspay/connector-service/commit/7bdd9f3143fe9a201cb9414c3505b7ba796a73fc))

### Miscellaneous Tasks

- **grace:** Fix the 3DS leg count and replace the self-generated test oracle ([#2326](https://github.com/juspay/connector-service/pull/2326)) ([`f5b8e98`](https://github.com/juspay/connector-service/commit/f5b8e987a57d91740ed23f4e1eea36618e049616))

**Full Changelog:** [`2026.09.18.0...2026.09.18.1`](https://github.com/juspay/connector-service/compare/2026.09.18.0...2026.09.18.1)

- - -

## 2026.09.18.0

### Bug Fixes

- **connector:** [dLocal] Fix Status mapping in PSync flow ([#2322](https://github.com/juspay/connector-service/pull/2322)) ([`1d56956`](https://github.com/juspay/connector-service/commit/1d569566978a9324eb294946aab456f9a922349b))

### Miscellaneous Tasks

- **grace:** GRACE v2 — one connector, many flows, one PR ([#2323](https://github.com/juspay/connector-service/pull/2323)) ([`186ab60`](https://github.com/juspay/connector-service/commit/186ab60e3f16e800eb51caa2f73b69c617393962))
- Update codeowners ([#2314](https://github.com/juspay/connector-service/pull/2314)) ([`88937b7`](https://github.com/juspay/connector-service/commit/88937b742ec8b9d4f004ecbcdd589da3bfed89cd))
- Remove prism-euler-maintainers from connector-integration codeowners ([#2321](https://github.com/juspay/connector-service/pull/2321)) ([`e0cb43a`](https://github.com/juspay/connector-service/commit/e0cb43a60b4b0679a0b88bf43c029bec1dd3d7ac))

**Full Changelog:** [`2026.09.17.0...2026.09.18.0`](https://github.com/juspay/connector-service/compare/2026.09.17.0...2026.09.18.0)

- - -

## 2026.09.17.0

### Features

- **Connector:** Kount khash payment token ([#2293](https://github.com/juspay/connector-service/pull/2293)) ([`3d39ab4`](https://github.com/juspay/connector-service/commit/3d39ab4cc60527a93317d2cfc79c8c34d061b607))

### Miscellaneous Tasks

- **grace:** Remove task_update ledger, grace/scripts/scripts, and test.rs.template ([#2312](https://github.com/juspay/connector-service/pull/2312)) ([`7cdeb77`](https://github.com/juspay/connector-service/commit/7cdeb7796a6216510423d5866a9693b2d6da2219))

### Build System / Dependencies

- **docker:** CARGO_BUILD_PROFILE build arg, defaulting to release ([#2310](https://github.com/juspay/connector-service/pull/2310)) ([`e5764f2`](https://github.com/juspay/connector-service/commit/e5764f24ea4a5bcefec424413e348f204c2a5f1a))

**Full Changelog:** [`2026.09.16.1...2026.09.17.0`](https://github.com/juspay/connector-service/compare/2026.09.16.1...2026.09.17.0)

- - -

## 2026.09.16.1

### Features

- **eligibility:** Check multiple payment methods per connector in one call ([#2226](https://github.com/juspay/connector-service/pull/2226)) ([`1ba9281`](https://github.com/juspay/connector-service/commit/1ba9281e1f7a137d22ec7cb6ec9e3cb51e003f0b))

### Bug Fixes

- **connector:** [Adyen] send store/splits for wallet payments and paymentdatasource for decrypted Google Pay ([#2309](https://github.com/juspay/connector-service/pull/2309)) ([`0081202`](https://github.com/juspay/connector-service/commit/00812023d712ab369bb1ea4d764758474c0e902b))
- **grpc:** Surface full error context in the converged UCS error log ([#2288](https://github.com/juspay/connector-service/pull/2288)) ([`a288f4c`](https://github.com/juspay/connector-service/commit/a288f4cf96b8c23059239db405a7fb71c1e82dfb))
- **psync:** Run connector pre-flight validation before dispatching a PSync ([#2271](https://github.com/juspay/connector-service/pull/2271)) ([`bfa6ef9`](https://github.com/juspay/connector-service/commit/bfa6ef9e8cb51f2c245abffcc08317ccb2be129d))

**Full Changelog:** [`2026.09.16.0...2026.09.16.1`](https://github.com/juspay/connector-service/compare/2026.09.16.0...2026.09.16.1)

- - -

## 2026.09.16.0

### Miscellaneous Tasks

- **grace:** Flow groups, staging allowlist, and built-in HS→UCS end-to-end ([#2306](https://github.com/juspay/connector-service/pull/2306)) ([`aa556c3`](https://github.com/juspay/connector-service/commit/aa556c3c26e80b0cc7067d80e61edea660c7f3d2))

**Full Changelog:** [`2026.09.15.4...2026.09.16.0`](https://github.com/juspay/connector-service/compare/2026.09.15.4...2026.09.16.0)

- - -

## 2026.09.15.4

### Bug Fixes

- **connector:** Checkout base url in production ([#2304](https://github.com/juspay/connector-service/pull/2304)) ([`3f8136b`](https://github.com/juspay/connector-service/commit/3f8136b2ddc77de0ef2d1bbc2cfde5b86e179d9f))
- BillingAddress.country fix for TRAVELHUB ([#2301](https://github.com/juspay/connector-service/pull/2301)) ([`ee4a6e3`](https://github.com/juspay/connector-service/commit/ee4a6e36869bae6d1a95456d1c50ff852b38e736))

**Full Changelog:** [`2026.09.15.3...2026.09.15.4`](https://github.com/juspay/connector-service/compare/2026.09.15.3...2026.09.15.4)

- - -

## 2026.09.15.3

### Features

- **connector:** Populate auth_code from connector response for checkout ([#2300](https://github.com/juspay/connector-service/pull/2300)) ([`ed73b8d`](https://github.com/juspay/connector-service/commit/ed73b8d50c026f17929fe13a472b8146c9517820))

**Full Changelog:** [`2026.09.15.2...2026.09.15.3`](https://github.com/juspay/connector-service/compare/2026.09.15.2...2026.09.15.3)

- - -

## 2026.09.15.2

### Miscellaneous Tasks

- **deja:** Pin deja to d587865 and migrate the Superposition read boundary ([#2299](https://github.com/juspay/connector-service/pull/2299)) ([`9772967`](https://github.com/juspay/connector-service/commit/977296719f315c9fdff252407f8bcdee329e5c46))

**Full Changelog:** [`2026.09.15.1...2026.09.15.2`](https://github.com/juspay/connector-service/compare/2026.09.15.1...2026.09.15.2)

- - -

## 2026.09.15.1

### Features

- **Connector:** Kount Refer the sessionId from metadata for DDC. ([#2266](https://github.com/juspay/connector-service/pull/2266)) ([`ef9524c`](https://github.com/juspay/connector-service/commit/ef9524ce6674d8f6ec4dd096a7e5dc043b04f25a))
- **connector:** Add Elavon PG (Elavon Payment Gateway) — Authorize, PSync, Capture, Void, Refund, RSync ([#2206](https://github.com/juspay/connector-service/pull/2206)) ([`67239bb`](https://github.com/juspay/connector-service/commit/67239bb8a1af832510e8a4e408cc9945729d7d08))
- **framework:** Per-flow terminal status enforcement framework ([#2228](https://github.com/juspay/connector-service/pull/2228)) ([`0161bd3`](https://github.com/juspay/connector-service/commit/0161bd398a494d7ce9a12c40b5cb05ad31920dee))

### Bug Fixes

- **connector:** [PAYHERE] make billing address/city/country optional ([#2297](https://github.com/juspay/connector-service/pull/2297)) ([`cf23aa4`](https://github.com/juspay/connector-service/commit/cf23aa40aef9220052516066e526ac4f5eb0627c))

**Full Changelog:** [`2026.09.15.0...2026.09.15.1`](https://github.com/juspay/connector-service/compare/2026.09.15.0...2026.09.15.1)

- - -

## 2026.09.15.0

### Features

- **connector:** [Trustly] Add support for closed loop payouts and Webhooks ([#2255](https://github.com/juspay/connector-service/pull/2255)) ([`980bdf6`](https://github.com/juspay/connector-service/commit/980bdf6dc74da30ed88e0b4f3a70fe0107af1461))

**Full Changelog:** [`2026.09.14.1...2026.09.15.0`](https://github.com/juspay/connector-service/compare/2026.09.14.1...2026.09.15.0)

- - -

## 2026.09.14.1

### Bug Fixes

- **metrics:** Remove the boot-time OTel superposition source gauge ([#2292](https://github.com/juspay/connector-service/pull/2292)) ([`0277e3e`](https://github.com/juspay/connector-service/commit/0277e3ee2a8187d91a88c4bf0e2c1e176042c479))

**Full Changelog:** [`2026.09.14.0...2026.09.14.1`](https://github.com/juspay/connector-service/compare/2026.09.14.0...2026.09.14.1)

- - -

## 2026.09.14.0

### Features

- **connector:** Merchante connector integration ([#2268](https://github.com/juspay/connector-service/pull/2268)) ([`4ae776b`](https://github.com/juspay/connector-service/commit/4ae776bb4911e0883e6b20d646ce2c64d6482e5f))

**Full Changelog:** [`2026.09.11.1...2026.09.14.0`](https://github.com/juspay/connector-service/compare/2026.09.11.1...2026.09.14.0)

- - -

## 2026.09.11.1

### Features

- **connector:**
  - Etisalat connector integration ([#2265](https://github.com/juspay/connector-service/pull/2265)) ([`e0e5f4b`](https://github.com/juspay/connector-service/commit/e0e5f4b1d063f7a1f5717c5f89d7b13002d12cf0))
  - Add ApplePay/GooglePay pre decryption, SetupMandate, and RepeatPayment flows for paydotcom ([#2269](https://github.com/juspay/connector-service/pull/2269)) ([`ca1ca2e`](https://github.com/juspay/connector-service/commit/ca1ca2ef65b15c723877061295647b2a68cb8ed7))
- **superposition:** Remote workspace with file fallback, déjà read boundary, sampler targeting key ([#2276](https://github.com/juspay/connector-service/pull/2276)) ([`b72509d`](https://github.com/juspay/connector-service/commit/b72509d77e3d9f56febe6938308228c214cdbe59))

**Full Changelog:** [`2026.09.11.0...2026.09.11.1`](https://github.com/juspay/connector-service/compare/2026.09.11.0...2026.09.11.1)

- - -

## 2026.09.11.0

### Bug Fixes

- **worldpayxml:** Map ISO8583 return code to network decline details ([#2289](https://github.com/juspay/connector-service/pull/2289)) ([`80e0874`](https://github.com/juspay/connector-service/commit/80e08745bb997532a49d64fad3b37ae1c24bb94c))

**Full Changelog:** [`2026.09.10.1...2026.09.11.0`](https://github.com/juspay/connector-service/compare/2026.09.10.1...2026.09.11.0)

- - -

## 2026.09.10.1

### Features

- **PAYHERE:** PayHere connector integration ([#2253](https://github.com/juspay/connector-service/pull/2253)) ([`d7a8d36`](https://github.com/juspay/connector-service/commit/d7a8d360a155023a78e121e77803d8035bf4235d))
- **connector:** Implement Authorize, PSync, Capture, Void, Refund, RSync for globalpaymentsheartland ([#2207](https://github.com/juspay/connector-service/pull/2207)) ([`beefc07`](https://github.com/juspay/connector-service/commit/beefc079dea399ed19099fb65c3c0bfd574bc6ed))

### Bug Fixes

- **ucs:** Record euler-assigned api_tag on outgoing golden log span ([#2284](https://github.com/juspay/connector-service/pull/2284)) ([`1b03823`](https://github.com/juspay/connector-service/commit/1b03823d2f74b0be25e19a0191927c0901bec217))
- **worldpayxml:** Surface approval code as auth_code, not network_txn_id ([#2272](https://github.com/juspay/connector-service/pull/2272)) ([`a64a96a`](https://github.com/juspay/connector-service/commit/a64a96a75ea47b2c23b6fdcca983898146cbe147))

**Full Changelog:** [`2026.09.10.0...2026.09.10.1`](https://github.com/juspay/connector-service/compare/2026.09.10.0...2026.09.10.1)

- - -

## 2026.09.10.0

### Features

- **Feature:** [Connector] Implementing NSure FRM Connector ([#2213](https://github.com/juspay/connector-service/pull/2213)) ([`2a722d3`](https://github.com/juspay/connector-service/commit/2a722d3540e8cff795c17becfedcebce814a2eb3))
- **deja:** Record/replay instrumentation for UCS — ART ([#2220](https://github.com/juspay/connector-service/pull/2220)) ([`f854060`](https://github.com/juspay/connector-service/commit/f854060bbfdaaa92749cac058b8d5461adce112a))
- **rapyd:** Mandates, zero-amount verification, decrypted wallets, DELETE void ([#2252](https://github.com/juspay/connector-service/pull/2252)) ([`dad19d0`](https://github.com/juspay/connector-service/commit/dad19d0f0a28b40c028b83deb009b75787dd0bfa))

### Miscellaneous Tasks

- **grace:** Realign the GRACE corpus with the current UCS contract ([#2251](https://github.com/juspay/connector-service/pull/2251)) ([`b1bc5db`](https://github.com/juspay/connector-service/commit/b1bc5db00d52b54dc050a3f647038805a5672612))

**Full Changelog:** [`2026.09.09.1...2026.09.10.0`](https://github.com/juspay/connector-service/compare/2026.09.09.1...2026.09.10.0)

- - -

## 2026.09.09.1

### Bug Fixes

- **external-services:** Retry once on connection closed before message completed ([#2257](https://github.com/juspay/connector-service/pull/2257)) ([`25df70b`](https://github.com/juspay/connector-service/commit/25df70b7bcaeef9c513d11f44541be75ed3ed201))

**Full Changelog:** [`2026.09.09.0...2026.09.09.1`](https://github.com/juspay/connector-service/compare/2026.09.09.0...2026.09.09.1)

- - -

## 2026.09.09.0

### Features

- **connector:** Add globalpay webhooks and postauthenticate flow ([#2229](https://github.com/juspay/connector-service/pull/2229)) ([`bb2249e`](https://github.com/juspay/connector-service/commit/bb2249e8a37fac53bd18679517357a36bc3da0df))
- **twoc_twop_paco:** Send billing email via generalPayerDetails and add cardHolderName fallback ([#2250](https://github.com/juspay/connector-service/pull/2250)) ([`0fa2dcd`](https://github.com/juspay/connector-service/commit/0fa2dcd7c0fc07a1d52acf674cf96b90711bf675))

### Miscellaneous Tasks

- **clippy:** Disallow raw entropy/clock calls in connector code ([#2256](https://github.com/juspay/connector-service/pull/2256)) ([`f893a73`](https://github.com/juspay/connector-service/commit/f893a73fbcba1ff7e3ebbb1e9b4ba001b2eea626))

**Full Changelog:** [`2026.09.08.0...2026.09.09.0`](https://github.com/juspay/connector-service/compare/2026.09.08.0...2026.09.09.0)

- - -

## 2026.09.08.0

### Features

- **connector:** [PAY.COM] add Pay.com connector — Authorize (3DS + no-3DS), PSync, Capture, Void, Refund, RSync ([#2223](https://github.com/juspay/connector-service/pull/2223)) ([`e0aa0db`](https://github.com/juspay/connector-service/commit/e0aa0db5b9a62838d313b9595e9d08af98dfeeb3))
- **wallet:** [Paysafe] Implement a new wallet neteller ([#2216](https://github.com/juspay/connector-service/pull/2216)) ([`5b1a13a`](https://github.com/juspay/connector-service/commit/5b1a13ac46b18b51ecdda4a7f7412d10e2f0a4ce))

**Full Changelog:** [`2026.09.07.2...2026.09.08.0`](https://github.com/juspay/connector-service/compare/2026.09.07.2...2026.09.08.0)

- - -

## 2026.09.07.2

### Bug Fixes

- **grpc-server:** Add missing apply_url_overrides on outgoing connector calls ([#2254](https://github.com/juspay/connector-service/pull/2254)) ([`bff7fb2`](https://github.com/juspay/connector-service/commit/bff7fb264421a17e7f3d1622504e27cac3596403))

**Full Changelog:** [`2026.09.07.1...2026.09.07.2`](https://github.com/juspay/connector-service/compare/2026.09.07.1...2026.09.07.2)

- - -

## 2026.09.07.1

### Features

- **proto:** PaymentMethodType enum gaps + sender_payment_instrument_id on authorize response ([#2244](https://github.com/juspay/connector-service/pull/2244)) ([`5eff10e`](https://github.com/juspay/connector-service/commit/5eff10ed2154f8dbc12a8dc1da8bd0d69e89ddbd))

### Bug Fixes

- **adyen:** Support Wallet payment methods in SetupMandate (Apple Pay / Google Pay) ([#2240](https://github.com/juspay/connector-service/pull/2240)) ([`829a727`](https://github.com/juspay/connector-service/commit/829a727336d8bd752dbf454c84b4f9235beb9a56))
- **pii:** Mask email fields in connector transformers ([#2242](https://github.com/juspay/connector-service/pull/2242)) ([`0cb0501`](https://github.com/juspay/connector-service/commit/0cb0501fd0374678e06feb2945465b1c2d0b47aa))
- **prism:** Connector transformer parity fixes (cybersource metadata, authorizedotnet held-for-review) ([#2243](https://github.com/juspay/connector-service/pull/2243)) ([`9388381`](https://github.com/juspay/connector-service/commit/93883811d5f7348394f6bd52dd99c82347f179b9))
- **stripe:**
  - Support reused PaymentMethod token in SetupMandate ([#2241](https://github.com/juspay/connector-service/pull/2241)) ([`d6e3ee5`](https://github.com/juspay/connector-service/commit/d6e3ee5ef45373310bdad8964e2045c381b89b87))
  - Implement CardDetailsForNetworkTransactionId, fix classifier misclassification ([#2245](https://github.com/juspay/connector-service/pull/2245)) ([`cff965b`](https://github.com/juspay/connector-service/commit/cff965bf2bb58c2ba335f3e72f8d518f6edd092b))

### Refactors

- **logs:** Remove duplicate connector outgoing request logs ([#2238](https://github.com/juspay/connector-service/pull/2238)) ([`beb0260`](https://github.com/juspay/connector-service/commit/beb0260ee30df90af8bb7acb70c8648311868d6e))

**Full Changelog:** [`2026.09.07.0...2026.09.07.1`](https://github.com/juspay/connector-service/compare/2026.09.07.0...2026.09.07.1)

- - -

## 2026.09.07.0

### Features

- **connector:**
  - Implement D24 (Directa24) WebPay Authorize, PSync, Refund and RSync ([#2212](https://github.com/juspay/connector-service/pull/2212)) ([`37aff07`](https://github.com/juspay/connector-service/commit/37aff078dd8dce97a002d1cb9124a51d10389bf2))
  - Globalpay wallet integration ([#2215](https://github.com/juspay/connector-service/pull/2215)) ([`8da7353`](https://github.com/juspay/connector-service/commit/8da7353c54aee6978fd763bdb42f75911d8181d2))

**Full Changelog:** [`2026.09.04.2...2026.09.07.0`](https://github.com/juspay/connector-service/compare/2026.09.04.2...2026.09.07.0)

- - -

## 2026.09.04.2

### Features

- **connector:** [PayNearMe] add connector with Authorize, PSync, Void, Refund, RSync for cards ([#2221](https://github.com/juspay/connector-service/pull/2221)) ([`f590ae5`](https://github.com/juspay/connector-service/commit/f590ae5889b8f53472379cd485eea7ec53cd5680))

### Bug Fixes

- **adyen:** Thread test_mode through SetupRecurring, VoidPC, IncrementalAuthorization ([#2239](https://github.com/juspay/connector-service/pull/2239)) ([`2c988f9`](https://github.com/juspay/connector-service/commit/2c988f92a7784394fd18d0ac7a505ea9ae4bcd2a))

**Full Changelog:** [`2026.09.04.1...2026.09.04.2`](https://github.com/juspay/connector-service/compare/2026.09.04.1...2026.09.04.2)

- - -

## 2026.09.04.1

### Features

- **connector:** [WORLDPAYXML] add account funding transaction (AFT) support ([#2209](https://github.com/juspay/connector-service/pull/2209)) ([`595dc31`](https://github.com/juspay/connector-service/commit/595dc31bb63c271c4dfcf8541e527ffb98c23004))
- **ucs:** Carry customer date of birth on the Authorize path ([#2211](https://github.com/juspay/connector-service/pull/2211)) ([`79f31ba`](https://github.com/juspay/connector-service/commit/79f31bac4ffbd99b1be8ce2e8fba4bb7088adc27))

### Bug Fixes

- **TAMARA:** Sending refundId in tamara webhooks response ([#2232](https://github.com/juspay/connector-service/pull/2232)) ([`a38ced4`](https://github.com/juspay/connector-service/commit/a38ced490c9f9ec6eee6f4f21721e6aa8b139a63))
- Single sanctioned source for every entropy and clock read in connector code ([#2224](https://github.com/juspay/connector-service/pull/2224)) ([`22e2fb6`](https://github.com/juspay/connector-service/commit/22e2fb6c431069c2d59d3c66e9219232169f9549))

**Full Changelog:** [`2026.09.04.0...2026.09.04.1`](https://github.com/juspay/connector-service/compare/2026.09.04.0...2026.09.04.1)

- - -

## 2026.09.04.0

### Bug Fixes

- **GRABPAY:** Adding rawConnectorStatus in sync responses ([#2225](https://github.com/juspay/connector-service/pull/2225)) ([`4bee369`](https://github.com/juspay/connector-service/commit/4bee369c77cf9b46fed9c26dd4c9152c574521e2))
- **connector:** Align authorizedotnet, cybersource and adyen response parsing with hyperswitch ([#2227](https://github.com/juspay/connector-service/pull/2227)) ([`049a15c`](https://github.com/juspay/connector-service/commit/049a15c3d5e2718b617567afbf7092a7b349f62a))

**Full Changelog:** [`2026.09.03.1...2026.09.04.0`](https://github.com/juspay/connector-service/compare/2026.09.03.1...2026.09.04.0)

- - -

## 2026.09.03.1

### Features

- **Feature:** [Generic] Implementing Webhooks support for Payouts ([#2153](https://github.com/juspay/connector-service/pull/2153)) ([`acc9060`](https://github.com/juspay/connector-service/commit/acc906015bc2305bea01d1f149e688016f21b05a))
- **connector:**
  - [JPMORGAN ORBITAL] add JP Morgan Orbital connector with Card Authorize (3DS + non-3DS) ([#2187](https://github.com/juspay/connector-service/pull/2187)) ([`59684fe`](https://github.com/juspay/connector-service/commit/59684fe20abe268b7843bc22e76cb336a88dcf7e))
  - [GRABPAY] fall back to HMAC one-time-charge status api ([#2208](https://github.com/juspay/connector-service/pull/2208)) ([`fbc8b29`](https://github.com/juspay/connector-service/commit/fbc8b2947d360d8f0cfe9038e62a9ee5578f52c6))
  - [QWIKCILVER] map raw connector status on Authorize a… ([#2222](https://github.com/juspay/connector-service/pull/2222)) ([`ed7e54a`](https://github.com/juspay/connector-service/commit/ed7e54a3bdbc1a8a1c75c7a2ae1e31234ca0cd6d))
  - Add New Connector TRAVELHUB ([#2175](https://github.com/juspay/connector-service/pull/2175)) ([`bcc5fc7`](https://github.com/juspay/connector-service/commit/bcc5fc76c4480b6884a18ab15dba1abee32eb0d4))

**Full Changelog:** [`2026.09.03.0...2026.09.03.1`](https://github.com/juspay/connector-service/compare/2026.09.03.0...2026.09.03.1)

- - -

## 2026.09.03.0

### Features

- **certification:** Certify adyen, cybersource, tsys live for core payment flows ([#2198](https://github.com/juspay/connector-service/pull/2198)) ([`7d1b203`](https://github.com/juspay/connector-service/commit/7d1b203808048e027fb68adbc8b99862fc0b0a87))
- **connector:**
  - [SAFERPAY] add Saferpay connector — Authorize, PSync, Capture, Void, Refund, RSync ([#2183](https://github.com/juspay/connector-service/pull/2183)) ([`b0d5b02`](https://github.com/juspay/connector-service/commit/b0d5b028c7eadf85a65545df61adc8293102e286))
  - GlobalPay connector integration ([#2203](https://github.com/juspay/connector-service/pull/2203)) ([`b4a3872`](https://github.com/juspay/connector-service/commit/b4a38722c8e77a17fd106014a6b8d64e316bffa9))
  - Add `account_funded_transactions` support for checkout connector ([#2194](https://github.com/juspay/connector-service/pull/2194)) ([`d843a5a`](https://github.com/juspay/connector-service/commit/d843a5a781733d3757f8840d4a29a63fba726d18))
  - [Worldpayxml] implement pass through 3ds ([#2202](https://github.com/juspay/connector-service/pull/2202)) ([`c876c6c`](https://github.com/juspay/connector-service/commit/c876c6c182e93656a24210641cd2dbe79147dd5b))
- **ilixium:** Capture the card-on-file token from the auth response ([#2217](https://github.com/juspay/connector-service/pull/2217)) ([`e78e0d5`](https://github.com/juspay/connector-service/commit/e78e0d5dcd3ea8b9446ac67b1bc7f6e24b87d78d))

**Full Changelog:** [`2026.09.02.0...2026.09.03.0`](https://github.com/juspay/connector-service/compare/2026.09.02.0...2026.09.03.0)

- - -

## 2026.09.02.0

### Features

- **connector:** [Truelayer] extend returning customer flow to the webhook path ([#2196](https://github.com/juspay/connector-service/pull/2196)) ([`37ccd7d`](https://github.com/juspay/connector-service/commit/37ccd7d5df78209edc2415ae5fb67338f3674760))

**Full Changelog:** [`2026.09.01.1...2026.09.02.0`](https://github.com/juspay/connector-service/compare/2026.09.01.1...2026.09.02.0)

- - -

## 2026.09.01.1

### Features

- **connector:** [WORLDPAYXML] add 3DS2 (Cardinal) support ([#2182](https://github.com/juspay/connector-service/pull/2182)) ([`526aa37`](https://github.com/juspay/connector-service/commit/526aa37e83ae0e344388475cdedc65e52e3eeac0))
- **fiservcommercehub:** Map merchant_order_id and metadata.merchant_invoice_id to merchantOrderId and merchantInvoiceNumber ([#2177](https://github.com/juspay/connector-service/pull/2177)) ([`4d044a8`](https://github.com/juspay/connector-service/commit/4d044a831227c42d6114014051d8c8aa6c6ee9fa))

### Bug Fixes

- **connector:** [datatrans] googlepay 3ds ([#2200](https://github.com/juspay/connector-service/pull/2200)) ([`d5b550b`](https://github.com/juspay/connector-service/commit/d5b550b5e462f5758aecfe7ea5216f46a755f771))

**Full Changelog:** [`2026.09.01.0...2026.09.01.1`](https://github.com/juspay/connector-service/compare/2026.09.01.0...2026.09.01.1)

- - -

## 2026.09.01.0

### Features

- **pre-authenticate:** Resolve connector variant in preAuthN, support FRM (Kount) via x-frm-connector ([#2172](https://github.com/juspay/connector-service/pull/2172)) ([`a70c29a`](https://github.com/juspay/connector-service/commit/a70c29ab8ce843dafd9c02b8bcd4ba328311ca0e))

### Bug Fixes

- **ci:** Require specs.json for connector-name detection ([#2201](https://github.com/juspay/connector-service/pull/2201)) ([`1dae09d`](https://github.com/juspay/connector-service/commit/1dae09d434e9cec6ef1ca59593e3ba27aae9043b))

**Full Changelog:** [`2026.08.31.1...2026.09.01.0`](https://github.com/juspay/connector-service/compare/2026.08.31.1...2026.09.01.0)

- - -

## 2026.08.31.1

### Features

- **connector:** Add moneris 3DS flows ([#2179](https://github.com/juspay/connector-service/pull/2179)) ([`1bcc6bd`](https://github.com/juspay/connector-service/commit/1bcc6bd7c5b375397228458a80d9eb25e4ed4dd9))
- **framework:** Add account_funded_transactions support in payment request ([#2188](https://github.com/juspay/connector-service/pull/2188)) ([`46520cb`](https://github.com/juspay/connector-service/commit/46520cb258cefd0c3264dd6ed87b3b7daa6e2296))
- **payouts:** Add merchant_request_id field to payout gRPC requests and use it in Gotyme connector ([#2193](https://github.com/juspay/connector-service/pull/2193)) ([`e085466`](https://github.com/juspay/connector-service/commit/e0854669a95d3f27dfa4cfd559149282a88076a3))

### Bug Fixes

- **ci:** Derive connector names from real directories, not diff-path regex ([#2197](https://github.com/juspay/connector-service/pull/2197)) ([`34fcb42`](https://github.com/juspay/connector-service/commit/34fcb42b31c469cc0dc5a23b8bbc27be18ac8e8a))

**Full Changelog:** [`2026.08.31.0...2026.08.31.1`](https://github.com/juspay/connector-service/compare/2026.08.31.0...2026.08.31.1)

- - -

## 2026.08.31.0

### Features

- **connector:**
  - Add par support in checkout and worldpayxml connector ([#2189](https://github.com/juspay/connector-service/pull/2189)) ([`6c7526e`](https://github.com/juspay/connector-service/commit/6c7526e1240c15d0fda1df2d721cae989a97d9c6))
  - Plaid Link token native app identifier support ([#2192](https://github.com/juspay/connector-service/pull/2192)) ([`f16c89a`](https://github.com/juspay/connector-service/commit/f16c89a71953b3d23a526009f17cb29a5efef2e5))

**Full Changelog:** [`2026.08.28.0...2026.08.31.0`](https://github.com/juspay/connector-service/compare/2026.08.28.0...2026.08.31.0)

- - -

## 2026.08.28.0

### Features

- **connector:** [STRIPE] Google Pay decryption, and route predecrypted wallets through /v1/tokens ([#2120](https://github.com/juspay/connector-service/pull/2120)) ([`3466a0f`](https://github.com/juspay/connector-service/commit/3466a0ffefa71d974e53475dba0247691b85a993))
- **core:** Add masked_connector_response with per-connector key allowlist ([#2050](https://github.com/juspay/connector-service/pull/2050)) ([`1b8fa7c`](https://github.com/juspay/connector-service/commit/1b8fa7c9ece79559dcefeaf9010c8b30be9b0067))

**Full Changelog:** [`2026.08.27.1...2026.08.28.0`](https://github.com/juspay/connector-service/compare/2026.08.27.1...2026.08.28.0)

- - -

## 2026.08.27.1

### Features

- **connector:**
  - Add moneris wallet payment method ([#2155](https://github.com/juspay/connector-service/pull/2155)) ([`71241a5`](https://github.com/juspay/connector-service/commit/71241a518d15b911fbb878639663fb1aa2bdd073))
  - [GoTyme] Add gotyme_sanlam payout connector ([#1983](https://github.com/juspay/connector-service/pull/1983)) ([`3df5eb7`](https://github.com/juspay/connector-service/commit/3df5eb702ec8eeaf8222f91a8bd3b0695e697d1c))
- **framework:** Add `payment_account_reference` field in payment response ([#2186](https://github.com/juspay/connector-service/pull/2186)) ([`2c5afe6`](https://github.com/juspay/connector-service/commit/2c5afe6f3211e71055057461da29d7c77f3c3768))

### Bug Fixes

- **framework:** Arc wrap Connectors config to fix Stripe test stack overflow ([#2185](https://github.com/juspay/connector-service/pull/2185)) ([`a3430ce`](https://github.com/juspay/connector-service/commit/a3430ce7f5088a00fe838ac9701d5025e71caac4))
- **ucs:** Record res_code as integer and populate response body/headers on error path in outgoing golden log ([#2184](https://github.com/juspay/connector-service/pull/2184)) ([`68ccaa2`](https://github.com/juspay/connector-service/commit/68ccaa2504483f823e2e5a54ad79531cc646225e))

**Full Changelog:** [`2026.08.27.0...2026.08.27.1`](https://github.com/juspay/connector-service/compare/2026.08.27.0...2026.08.27.1)

- - -

## 2026.08.27.0

### Features

- **connector:**
  - [WORLDPAYWPG] wallets, stored credentials and recurring flows ([#2122](https://github.com/juspay/connector-service/pull/2122)) ([`2614bd0`](https://github.com/juspay/connector-service/commit/2614bd0a1026285b88bb7599e6986839a931b3b7))
  - [CHECKOUT] complete wallet decryption — mandates, token passthrough, and tokenization ([#2121](https://github.com/juspay/connector-service/pull/2121)) ([`ebaf50d`](https://github.com/juspay/connector-service/commit/ebaf50d2fa6ab3cb6513e35b1e8e5cb997619990))
- Unified split settlement contract + Adyen dual-read ([#2157](https://github.com/juspay/connector-service/pull/2157)) ([`ef325b1`](https://github.com/juspay/connector-service/commit/ef325b19247cf1052f0a8f8d24f38cabbd7e7409))

### Bug Fixes

- **connector:** [WORLDPAYWPG] fix PSync/RSync response parsing ([#2130](https://github.com/juspay/connector-service/pull/2130)) ([`d79d982`](https://github.com/juspay/connector-service/commit/d79d982b9db4a72f720cf5041c807d39acb6a9e0))
- **connectors:** [fiservcommercehub, celero] correct network_decline_code/network_advice_code mapping ([#2169](https://github.com/juspay/connector-service/pull/2169)) ([`24ba83c`](https://github.com/juspay/connector-service/commit/24ba83ca8d6a1d3d502026cd94ff2a8a704f02ae))

**Full Changelog:** [`2026.08.25.1...2026.08.27.0`](https://github.com/juspay/connector-service/compare/2026.08.25.1...2026.08.27.0)

- - -

## 2026.08.25.1

### Bug Fixes

- **log:** Decode _DOT_ in target paths and add dev log field config ([#2176](https://github.com/juspay/connector-service/pull/2176)) ([`35f28b4`](https://github.com/juspay/connector-service/commit/35f28b4dc5cc539fcbe9bca9e767b4ac14eda0d8))

**Full Changelog:** [`2026.08.25.0...2026.08.25.1`](https://github.com/juspay/connector-service/compare/2026.08.25.0...2026.08.25.1)

- - -

## 2026.08.25.0

### Bug Fixes

- **connectors:** [tsys_transit] fix setup mandate flow ([#2171](https://github.com/juspay/connector-service/pull/2171)) ([`9da948d`](https://github.com/juspay/connector-service/commit/9da948d50869c3c2ed7228a0d19d1fe289f0d786))
- **framework:** Add Gcash to PaymentMethodType to PaymentMethod Mapping ([#2131](https://github.com/juspay/connector-service/pull/2131)) ([`e824992`](https://github.com/juspay/connector-service/commit/e824992783fe1e1f6f0475bd60e2dbfb94a9e5f9))

**Full Changelog:** [`2026.08.24.0...2026.08.25.0`](https://github.com/juspay/connector-service/compare/2026.08.24.0...2026.08.25.0)

- - -

## 2026.08.24.0

### Features

- **truelayer:** Add bank name support for open banking payments ([#2166](https://github.com/juspay/connector-service/pull/2166)) ([`f829d1a`](https://github.com/juspay/connector-service/commit/f829d1aa230d41bf7803a909417124e59a9393d6))

### Bug Fixes

- **clippy:** Drop two useless format! calls failing CI ([#2167](https://github.com/juspay/connector-service/pull/2167)) ([`5c0befa`](https://github.com/juspay/connector-service/commit/5c0beface6fd3fb13d43264337727acebb164cf4))

### Documentation

- Remove php sdk references ([#2144](https://github.com/juspay/connector-service/pull/2144)) ([`c1ef97a`](https://github.com/juspay/connector-service/commit/c1ef97ae66ed8518198d826bdd1cd4cfa2188be5))

**Full Changelog:** [`2026.08.20.3...2026.08.24.0`](https://github.com/juspay/connector-service/compare/2026.08.20.3...2026.08.24.0)

- - -

## 2026.08.20.3

### Bug Fixes

- **connectors:** [tsys_transit] send NTID in merchant initiated nitd transactions ([#2163](https://github.com/juspay/connector-service/pull/2163)) ([`377bc4e`](https://github.com/juspay/connector-service/commit/377bc4e0ba4ab1d6488521a8752f6bfb1890f982))

**Full Changelog:** [`2026.08.20.2...2026.08.20.3`](https://github.com/juspay/connector-service/compare/2026.08.20.2...2026.08.20.3)

- - -

## 2026.08.20.2

### Features

- **connector:** Worldpay Raft Connector Integration ([#2138](https://github.com/juspay/connector-service/pull/2138)) ([`ce5dbe0`](https://github.com/juspay/connector-service/commit/ce5dbe003bdca61fec02b0265c3dd64264ad9c12))

### Refactors

- **connector:** Add card payment method support (with RSA/AES encryption) ([#2151](https://github.com/juspay/connector-service/pull/2151)) ([`0a9d576`](https://github.com/juspay/connector-service/commit/0a9d576501d8dd75e9422ae4eb8b154aa62c9cfd))

**Full Changelog:** [`2026.08.20.1...2026.08.20.2`](https://github.com/juspay/connector-service/compare/2026.08.20.1...2026.08.20.2)

- - -

## 2026.08.20.1

### Features

- **connector:** Add Elavon repeat payment flow ([#2149](https://github.com/juspay/connector-service/pull/2149)) ([`dfab298`](https://github.com/juspay/connector-service/commit/dfab298734724e211b1155c73649f5aec692e53b))

### Bug Fixes

- **connectors:** [tsys_transit] add support for syncing manual capture payments ([#2160](https://github.com/juspay/connector-service/pull/2160)) ([`8bfb0aa`](https://github.com/juspay/connector-service/commit/8bfb0aa03ad78264af91d669dffa3bf8b655abd1))

### Miscellaneous Tasks

- Add issue template ([#2158](https://github.com/juspay/connector-service/pull/2158)) ([`a0c98c3`](https://github.com/juspay/connector-service/commit/a0c98c333e123e41911d74c69a4047fa7ef299fd))

**Full Changelog:** [`2026.08.20.0...2026.08.20.1`](https://github.com/juspay/connector-service/compare/2026.08.20.0...2026.08.20.1)

- - -

## 2026.08.20.0

### Features

- **connector:**
  - [ilixium] add Ilixium connector with all six core flows ([#2125](https://github.com/juspay/connector-service/pull/2125)) ([`3d5ed5c`](https://github.com/juspay/connector-service/commit/3d5ed5c804ef31e988d048dd87e3e32964854e59))
  - [Trustly] Implementation ([#2068](https://github.com/juspay/connector-service/pull/2068)) ([`5d67244`](https://github.com/juspay/connector-service/commit/5d67244a0b7baefd990aefeb9145b93a839cb947))

### Bug Fixes

- **events:** Serialize connector payloads as JSON text ([#2077](https://github.com/juspay/connector-service/pull/2077)) ([`b19b733`](https://github.com/juspay/connector-service/commit/b19b73334f4066de9b6b5b287904b096966dea34))
- **log:** Normalize dotted source fields in log transformations ([#2154](https://github.com/juspay/connector-service/pull/2154)) ([`49d73fb`](https://github.com/juspay/connector-service/commit/49d73fb3d26bc6739af7535ed66b758c1980df0d))

**Full Changelog:** [`2026.08.19.0...2026.08.20.0`](https://github.com/juspay/connector-service/compare/2026.08.19.0...2026.08.20.0)

- - -

## 2026.08.19.0

### Features

- **connector:** Moneris Connector Integration ([#2127](https://github.com/juspay/connector-service/pull/2127)) ([`7aa0b8b`](https://github.com/juspay/connector-service/commit/7aa0b8b69cf23ffa5d721707b839e7a80add590d))
- **shadow:** Add x-org-id header to outgoing shadow mode requests ([#2148](https://github.com/juspay/connector-service/pull/2148)) ([`d452e76`](https://github.com/juspay/connector-service/commit/d452e769c5acce8fca48ca1a45124d7b03fb0c4d))

**Full Changelog:** [`2026.08.18.1...2026.08.19.0`](https://github.com/juspay/connector-service/compare/2026.08.18.1...2026.08.19.0)

- - -

## 2026.08.18.1

### Features

- **connector:** Implement Authorize (Card, non-3DS + 3DS redirect), PSync, Capture, Void, Refund and RSync for citigate ([#2124](https://github.com/juspay/connector-service/pull/2124)) ([`6afccff`](https://github.com/juspay/connector-service/commit/6afccff73895a7fdc752c180d665148bfe46a8b3))
- **qwikcilver:** Add payment method eligibility check ([#2135](https://github.com/juspay/connector-service/pull/2135)) ([`91d0a3d`](https://github.com/juspay/connector-service/commit/91d0a3d9c11adf95b6c9ea4d7eff743632043203))
- **tamara:** Override prod with sbx url ([#2147](https://github.com/juspay/connector-service/pull/2147)) ([`f88c0a3`](https://github.com/juspay/connector-service/commit/f88c0a3f07b76c426ed5dd7e6a10a35e5245f8fc))

### Documentation

- **sdk/payout-service:** Add per-operation docs for java, node, pyth… ([#2102](https://github.com/juspay/connector-service/pull/2102)) ([`b18837d`](https://github.com/juspay/connector-service/commit/b18837da41957ab7d0d5f3d3147367f4f1859d0e))

**Full Changelog:** [`2026.08.18.0...2026.08.18.1`](https://github.com/juspay/connector-service/compare/2026.08.18.0...2026.08.18.1)

- - -

## 2026.08.18.0

### Features

- **connector:** [Truelayer] Implementation ([#2047](https://github.com/juspay/connector-service/pull/2047)) ([`c108428`](https://github.com/juspay/connector-service/commit/c10842866847364522aa838db0f9fecc6ea01e0e))
- **logs:** Euler-parity golden-line sources + mapping config (on #2075) ([#2076](https://github.com/juspay/connector-service/pull/2076)) ([`4d43c1f`](https://github.com/juspay/connector-service/commit/4d43c1f9f668e4802194e9678552e19f5ddd5337))

### Bug Fixes

- **maya:** Capture missing response fields + surface raw connector response ([#2134](https://github.com/juspay/connector-service/pull/2134)) ([`317e347`](https://github.com/juspay/connector-service/commit/317e34743d61a5c87b59f32893194e8f7f93e51c))
- **sync:** Return merchant_transaction_id on failed payment sync response ([#2141](https://github.com/juspay/connector-service/pull/2141)) ([`a5a726d`](https://github.com/juspay/connector-service/commit/a5a726d59c1f15082fc6ac56096944ad4bd5ac55))

### Refactors

- **deps:** Make log_utils optional and fix default log format visibility ([#2137](https://github.com/juspay/connector-service/pull/2137)) ([`c470753`](https://github.com/juspay/connector-service/commit/c470753df1cd561d6c21eb3e5d3bebf973a300e0))

**Full Changelog:** [`2026.08.17.0...2026.08.18.0`](https://github.com/juspay/connector-service/compare/2026.08.17.0...2026.08.18.0)

- - -

## 2026.08.17.0

### Features

- **connector:** [Truelayer] Add support for Returning Customer Flow ([#1458](https://github.com/juspay/connector-service/pull/1458)) ([`7bbd9e2`](https://github.com/juspay/connector-service/commit/7bbd9e26c2f2e05bb48d16ae37914777326bb580))

### Documentation

- **grace:** Require superposition URL registration + URL patching for new connectors ([#2123](https://github.com/juspay/connector-service/pull/2123)) ([`00ff139`](https://github.com/juspay/connector-service/commit/00ff139ab81b7eaff6d26129db9da240bf5ff658))

**Full Changelog:** [`2026.08.14.1...2026.08.17.0`](https://github.com/juspay/connector-service/compare/2026.08.14.1...2026.08.17.0)

- - -

## 2026.08.14.1

### Bug Fixes

- **connector:** Read calida shop name from connector specific config ([#2106](https://github.com/juspay/connector-service/pull/2106)) ([`3419721`](https://github.com/juspay/connector-service/commit/34197214d6fa578b7dfc92afadde202867eac5fc))

**Full Changelog:** [`2026.08.14.0...2026.08.14.1`](https://github.com/juspay/connector-service/compare/2026.08.14.0...2026.08.14.1)

- - -

## 2026.08.14.0

### Features

- **observability:** Add typed connector request/response fields ([#2036](https://github.com/juspay/connector-service/pull/2036)) ([`f60796f`](https://github.com/juspay/connector-service/commit/f60796f614500d4047b9e1f2adf3dbd1a92bf428))

### Bug Fixes

- **connectors:** [tsys_transit] add support for psync and rsync ([#2100](https://github.com/juspay/connector-service/pull/2100)) ([`22ef532`](https://github.com/juspay/connector-service/commit/22ef5324ac33f2315034317f41a2977d97a9c72d))

**Full Changelog:** [`2026.08.13.1...2026.08.14.0`](https://github.com/juspay/connector-service/compare/2026.08.13.1...2026.08.14.0)

- - -

## 2026.08.13.1

### Features

- **connector:** [BOOST] add Boost Connect (BCPG) connector ([#2085](https://github.com/juspay/connector-service/pull/2085)) ([`24700fc`](https://github.com/juspay/connector-service/commit/24700fc069dd9054c524998fa9e2102e7f6937ab))

### Bug Fixes

- **connector:** Add missing payment method type mapping and Stripe MIT parity fix ([#2096](https://github.com/juspay/connector-service/pull/2096)) ([`a90d84f`](https://github.com/juspay/connector-service/commit/a90d84f450fb604a09fbfb94520c338c13e5eb46))
- **grabpay,maya:** Added superposition urls ([#2118](https://github.com/juspay/connector-service/pull/2118)) ([`9063e31`](https://github.com/juspay/connector-service/commit/9063e31d8d5e254ded498133d53981b86ae6bc66))

**Full Changelog:** [`2026.08.13.0...2026.08.13.1`](https://github.com/juspay/connector-service/compare/2026.08.13.0...2026.08.13.1)

- - -

## 2026.08.13.0

### Features

- **webhook:** Make x-auth header optional in incoming webhook flow ([#2098](https://github.com/juspay/connector-service/pull/2098)) ([`d5c7541`](https://github.com/juspay/connector-service/commit/d5c754160c8fd58ff176e258150d085fe4bcde3b))

**Full Changelog:** [`2026.08.12.1...2026.08.13.0`](https://github.com/juspay/connector-service/compare/2026.08.12.1...2026.08.13.0)

- - -

## 2026.08.12.1

### Features

- **logs:** Euler-compatible log structure with structured JSON fields ([#2094](https://github.com/juspay/connector-service/pull/2094)) ([`194eb39`](https://github.com/juspay/connector-service/commit/194eb394b072ed1a5f74ee6b7e5c93d843d272e7))

### Bug Fixes

- **fiservcommercehub:** Send normalized expiry year during MIT ([#2084](https://github.com/juspay/connector-service/pull/2084)) ([`cda6f23`](https://github.com/juspay/connector-service/commit/cda6f23ad673ceb0f57414384a27518aa2caac1f))
- **frm:** Drop payment_address field, promote address to PaymentAddress ([#2095](https://github.com/juspay/connector-service/pull/2095)) ([`5069a94`](https://github.com/juspay/connector-service/commit/5069a947be73cdfe87d97ce44958250b20da5755))
- **maya:** Return merchant transaction id in webhook event reference ([#2099](https://github.com/juspay/connector-service/pull/2099)) ([`1e83374`](https://github.com/juspay/connector-service/commit/1e8337459306b8dfaa020cca62dc1d8c27f69fd3))
- **superposition:** Temporarily remove kount from superposition config ([#2101](https://github.com/juspay/connector-service/pull/2101)) ([`3e7f35b`](https://github.com/juspay/connector-service/commit/3e7f35bc9a3d4ae73c3799834bffab6839ed962a))

**Full Changelog:** [`2026.08.12.0...2026.08.12.1`](https://github.com/juspay/connector-service/compare/2026.08.12.0...2026.08.12.1)

- - -

## 2026.08.12.0

### Features

- **payouts:** Surface vop response ([#2074](https://github.com/juspay/connector-service/pull/2074)) ([`e6f3af5`](https://github.com/juspay/connector-service/commit/e6f3af5cc20476a47f9ab19c66d7ed696b586dea))

### Bug Fixes

- **core:** Add ali_pay_hk to payment method type conversions ([#2092](https://github.com/juspay/connector-service/pull/2092)) ([`9355031`](https://github.com/juspay/connector-service/commit/935503116dea9fc04b3eff4be256fc2dda58760a))

**Full Changelog:** [`2026.08.11.3...2026.08.12.0`](https://github.com/juspay/connector-service/compare/2026.08.11.3...2026.08.12.0)

- - -

## 2026.08.11.3

### Features

- **fiservcommercehub:** Fallback PSync to referenceMerchantOrderId when connector_transaction_id is absent ([#2088](https://github.com/juspay/connector-service/pull/2088)) ([`f39ec0c`](https://github.com/juspay/connector-service/commit/f39ec0c7d193addae0aa5528a60cf71b4eb96528))
- **logs:** Config-driven log transformations and static values for golden log lines ([#2075](https://github.com/juspay/connector-service/pull/2075)) ([`4562af9`](https://github.com/juspay/connector-service/commit/4562af9659a3dae433da505fa91fcef35011f040))

### Bug Fixes

- **config:** Add missing plaid enum value to superposition connector dimension ([#2090](https://github.com/juspay/connector-service/pull/2090)) ([`fd34be9`](https://github.com/juspay/connector-service/commit/fd34be9f85320ef9e51c06d73144ddbf89f441d4))

### Refactors

- **connector:** Use cancellation reason in VoidPostRefund flow ([#2091](https://github.com/juspay/connector-service/pull/2091)) ([`9c34127`](https://github.com/juspay/connector-service/commit/9c34127c0dac2743c306843cd41403e614f01536))

**Full Changelog:** [`2026.08.11.2...2026.08.11.3`](https://github.com/juspay/connector-service/compare/2026.08.11.2...2026.08.11.3)

- - -

## 2026.08.11.2

### Features

- **connector:** GrabPay connector integration ([#2063](https://github.com/juspay/connector-service/pull/2063)) ([`aefd947`](https://github.com/juspay/connector-service/commit/aefd947fbedda01382e81a43eb80aa5983ca51e1))

### Bug Fixes

- **kount:** Map billing/shipping addresses, relay AVS/CVV, and return DDC script only ([#2081](https://github.com/juspay/connector-service/pull/2081)) ([`02e4716`](https://github.com/juspay/connector-service/commit/02e471697207a2d8a8bf50ab944eaf17fe7df1a9))

**Full Changelog:** [`2026.08.11.1...2026.08.11.2`](https://github.com/juspay/connector-service/compare/2026.08.11.1...2026.08.11.2)

- - -

## 2026.08.11.1

### Features

- **paysafe:** Support Google Pay PAN_ONLY with 3DS challenge ([#2087](https://github.com/juspay/connector-service/pull/2087)) ([`a96f01d`](https://github.com/juspay/connector-service/commit/a96f01d01ec38d092c68eb0d13a696c59835cca9))

### Bug Fixes

- **kount:** Made changes in Order info payload ([#2083](https://github.com/juspay/connector-service/pull/2083)) ([`f7d0ee9`](https://github.com/juspay/connector-service/commit/f7d0ee96e8a0cad14e5ec8fa0cf5efc22d5ad442))

**Full Changelog:** [`2026.08.11.0...2026.08.11.1`](https://github.com/juspay/connector-service/compare/2026.08.11.0...2026.08.11.1)

- - -

## 2026.08.11.0

### Bug Fixes

- **netcetera:** Fix Authenticate response parity and card-proxy expiry handling ([#2070](https://github.com/juspay/connector-service/pull/2070)) ([`dffd562`](https://github.com/juspay/connector-service/commit/dffd562e04a04c8a9e9f32e2b8b9a66bd259f0be))

**Full Changelog:** [`2026.08.10.1...2026.08.11.0`](https://github.com/juspay/connector-service/compare/2026.08.10.1...2026.08.11.0)

- - -

## 2026.08.10.1

### Bug Fixes

- **connector:** [fiuu] revert hardcoded Failure status on error arm ([#2079](https://github.com/juspay/connector-service/pull/2079)) ([`1797013`](https://github.com/juspay/connector-service/commit/1797013fcdb009af57ff606257cf4004e7a976c3))
- **novalnet:**
  - Keep attempt status on API FAILURE to match Hyperswitch (issue #17033) ([#1680](https://github.com/juspay/connector-service/pull/1680)) ([`13a5707`](https://github.com/juspay/connector-service/commit/13a570713950f3e2bfa4a1c198917e011de96bf1))
  - Preserve attempt status on PSync API failure ([#17031](https://github.com/juspay/connector-service/pull/17031)) ([#1668](https://github.com/juspay/connector-service/pull/1668)) ([`e430007`](https://github.com/juspay/connector-service/commit/e430007866d11debd81a5c2172e7d3ea95438ed2))
  - Keep attempt status on SetupMandate API FAILURE to match Hyperswitch ([#1853](https://github.com/juspay/connector-service/pull/1853)) ([`992d9c3`](https://github.com/juspay/connector-service/commit/992d9c3929ea8c3d9168ef4f098030e7ed15b37a))
  - Preserve attempt status on repeat_payment API failure ([#17033](https://github.com/juspay/connector-service/pull/17033)) ([#1633](https://github.com/juspay/connector-service/pull/1633)) ([`e8d0408`](https://github.com/juspay/connector-service/commit/e8d0408bb5efbb3ea30593a258bbd7f2227ae7c7))
- **paysafe:** Forward eciIndicator and implement no_three_ds via skip3ds ([#2073](https://github.com/juspay/connector-service/pull/2073)) ([`8b542bb`](https://github.com/juspay/connector-service/commit/8b542bbfab71bbb7bd33a5ce54a76e1dfd4e2a17))
- Increase Kotlin compiler file size limit ([#2082](https://github.com/juspay/connector-service/pull/2082)) ([`3878190`](https://github.com/juspay/connector-service/commit/3878190ac6cd24150b5ed2bf8c0d83a14410f25b))

**Full Changelog:** [`2026.08.10.0...2026.08.10.1`](https://github.com/juspay/connector-service/compare/2026.08.10.0...2026.08.10.1)

- - -

## 2026.08.10.0

### Features

- **connector:** Add new connector - MAYA ([#2017](https://github.com/juspay/connector-service/pull/2017)) ([`69f745f`](https://github.com/juspay/connector-service/commit/69f745f8d62f803418838b575464df39d4aedc60))
- **framework:** Add missing connector error code mapping ([#2078](https://github.com/juspay/connector-service/pull/2078)) ([`adacc01`](https://github.com/juspay/connector-service/commit/adacc0123fc3e0c58fa1c0f23885c837a8da7f9d))

**Full Changelog:** [`2026.08.07.1...2026.08.10.0`](https://github.com/juspay/connector-service/compare/2026.08.07.1...2026.08.10.0)

- - -

## 2026.08.07.1

### Features

- **connector:** Add support for santander pix payouts ([#2061](https://github.com/juspay/connector-service/pull/2061)) ([`086e814`](https://github.com/juspay/connector-service/commit/086e814e91a66bf7c629ee8544633b5a211d41f3))

**Full Changelog:** [`2026.08.07.0...2026.08.07.1`](https://github.com/juspay/connector-service/compare/2026.08.07.0...2026.08.07.1)

- - -

## 2026.08.07.0

### Features

- **webhooks:** Add merchant_transaction_id to RefundEventReference and MandateEventReference ([#2069](https://github.com/juspay/connector-service/pull/2069)) ([`efd6aee`](https://github.com/juspay/connector-service/commit/efd6aee864108c214383b7dc25c767391e7b40d1))
- Add payment method headers in shadow mode ([#2030](https://github.com/juspay/connector-service/pull/2030)) ([`5cb7d5e`](https://github.com/juspay/connector-service/commit/5cb7d5ee63781d0e36de54e8e0841b4e428792f7))

### Bug Fixes

- **connector:** [tsys_transit] fix payment request for visa transactions ([#2059](https://github.com/juspay/connector-service/pull/2059)) ([`4764e2a`](https://github.com/juspay/connector-service/commit/4764e2a46251459092ad88b1af5e44f76ca8ff95))

**Full Changelog:** [`2026.08.06.0...2026.08.07.0`](https://github.com/juspay/connector-service/compare/2026.08.06.0...2026.08.07.0)

- - -

## 2026.08.06.0

### Features

- **composite:** Support merchant_transaction_id as order id for connectors that treat order and transaction as same entity ([#2066](https://github.com/juspay/connector-service/pull/2066)) ([`fddaed1`](https://github.com/juspay/connector-service/commit/fddaed1889069bafc237097d1fe53bc5299ada4c))
- **connector:** [PLAID] add bank_name field to BankAccount ([#2054](https://github.com/juspay/connector-service/pull/2054)) ([`09f24ae`](https://github.com/juspay/connector-service/commit/09f24ae8a42cb52d45675d642fa126e28b4b61ac))

**Full Changelog:** [`2026.08.05.1...2026.08.06.0`](https://github.com/juspay/connector-service/compare/2026.08.05.1...2026.08.06.0)

- - -

## 2026.08.05.1

### Features

- **core:** Add connector_request_reference_id to WebhookDetailsResponse ([#2057](https://github.com/juspay/connector-service/pull/2057)) ([`6abff79`](https://github.com/juspay/connector-service/commit/6abff79ee27680e7a0f2a65b68d9785f3cdcf617))
- **framework:** Add Prop, PrivateLabel, and Dinacard card networks ([#2064](https://github.com/juspay/connector-service/pull/2064)) ([`26dba15`](https://github.com/juspay/connector-service/commit/26dba151149adcaaf31c58cfbb1ce0663f025a2d))
- **glomopay:** Map utr to refund_arn and enforce HTTPS callback URL ([#2055](https://github.com/juspay/connector-service/pull/2055)) ([`630b193`](https://github.com/juspay/connector-service/commit/630b193e0e20a4195bd5d33b2aeeb70830750da5))

### Bug Fixes

- **connector:** Fiuu real time payment response parity ([#2051](https://github.com/juspay/connector-service/pull/2051)) ([`32ea07f`](https://github.com/juspay/connector-service/commit/32ea07fbbbb4d14a99bca2d3bc852df67098db67))
- **demo:** Update prism and globalpay billing country ([#2053](https://github.com/juspay/connector-service/pull/2053)) ([`7108709`](https://github.com/juspay/connector-service/commit/7108709033be14e8edd3a634a0c4a5ca37051d47))
- Preserve connector HTTP client error semantics ([#2020](https://github.com/juspay/connector-service/pull/2020)) ([`057eb22`](https://github.com/juspay/connector-service/commit/057eb224049d57e4c6aa7e30f0dd9fa48324da0c))

**Full Changelog:** [`2026.08.05.0...2026.08.05.1`](https://github.com/juspay/connector-service/compare/2026.08.05.0...2026.08.05.1)

- - -

## 2026.08.05.0

### Features

- **connector:** [PLAID] add Plaid as authenticator connector ([#1975](https://github.com/juspay/connector-service/pull/1975)) ([`423af1e`](https://github.com/juspay/connector-service/commit/423af1e0d7247a9ec02e6154e975672a59b8e9da))
- **proto:** Add currency conversion support ([#2026](https://github.com/juspay/connector-service/pull/2026)) ([`2d194e3`](https://github.com/juspay/connector-service/commit/2d194e323e3ccceb0e89e10378f6198606b04a39))

### Bug Fixes

- **connector:** [paypal] populate sender_payment_instrument_id from payer response ([#2052](https://github.com/juspay/connector-service/pull/2052)) ([`0ee9a68`](https://github.com/juspay/connector-service/commit/0ee9a686d92830a1c4733d41bf1160b78dcd3bd5))
- **finix:** Report real HTTP status code for payment_method_token ([#17012](https://github.com/juspay/connector-service/pull/17012)) ([#1659](https://github.com/juspay/connector-service/pull/1659)) ([`8333132`](https://github.com/juspay/connector-service/commit/833313267390043646b0f39c13b652fec52d1c79))

**Full Changelog:** [`2026.08.04.0...2026.08.05.0`](https://github.com/juspay/connector-service/compare/2026.08.04.0...2026.08.05.0)

- - -

## 2026.08.04.0

### Bug Fixes

- **finix:** Surface RepeatPayment failures as response.Err by connector state ([#1803](https://github.com/juspay/connector-service/pull/1803)) ([`55d142e`](https://github.com/juspay/connector-service/commit/55d142ea17012592ff91947f72f89443d8cd4020))

**Full Changelog:** [`2026.08.03.1...2026.08.04.0`](https://github.com/juspay/connector-service/compare/2026.08.03.1...2026.08.04.0)

- - -

## 2026.08.03.1

### Features

- **connector:**
  - [dLocal] Update Recurring payments Flow ([#1880](https://github.com/juspay/connector-service/pull/1880)) ([`276fb8d`](https://github.com/juspay/connector-service/commit/276fb8de5ca2b2e0d36d6768961555e6493a66c1))
  - Deutschebank payouts ([#1481](https://github.com/juspay/connector-service/pull/1481)) ([`09a01d2`](https://github.com/juspay/connector-service/commit/09a01d203cc92caf3dffa3e8e3ad78bb61799822))

### Refactors

- **config:** [tsys_transit] update production url ([#2049](https://github.com/juspay/connector-service/pull/2049)) ([`03424c4`](https://github.com/juspay/connector-service/commit/03424c4a8fc644b8011a8c88b967820ba9fd6114))

### Miscellaneous Tasks

- Add backward compatibility comments on merchant_*_id fields ([#2048](https://github.com/juspay/connector-service/pull/2048)) ([`e5bc3db`](https://github.com/juspay/connector-service/commit/e5bc3dbc0a7fa1bbe8254be86ff0dd32f8ddcb99))

**Full Changelog:** [`2026.08.03.0...2026.08.03.1`](https://github.com/juspay/connector-service/compare/2026.08.03.0...2026.08.03.1)

- - -

## 2026.08.03.0

### Features

- **connector:** UCS parity batch — worldpay MC auth fields, payload descriptors, airwallex extended auth, nuvei network tokens ([#2013](https://github.com/juspay/connector-service/pull/2013)) ([`45351c2`](https://github.com/juspay/connector-service/commit/45351c251530eec82f4037a53766c1f22a2e2324))
- **core:** Superposition URL override support for all connector variants (payout, FRM, surcharge) ([#2024](https://github.com/juspay/connector-service/pull/2024)) ([`6df0f32`](https://github.com/juspay/connector-service/commit/6df0f32643a3018e4337eb350eb7c198b249b7fa))
- **events:** Stamp deployment version metadata on every connector event ([#1994](https://github.com/juspay/connector-service/pull/1994)) ([`777f10a`](https://github.com/juspay/connector-service/commit/777f10a6a9f70d0b63f007a1fe3dd848493f9d57))

### Bug Fixes

- **connector:** Add missing header value in finix connector ([#2027](https://github.com/juspay/connector-service/pull/2027)) ([`6ef277d`](https://github.com/juspay/connector-service/commit/6ef277d6fa3e5821ff76dee2ba440d0177910618))
- **tsys_transit:** Recurring & installment MIT cert cases + MOTO channel + card-family from PAN ([#1988](https://github.com/juspay/connector-service/pull/1988)) ([`d7d8ebf`](https://github.com/juspay/connector-service/commit/d7d8ebf56ac7da03575808f9f4c8572c08117e01))

**Full Changelog:** [`2026.07.31.0...2026.08.03.0`](https://github.com/juspay/connector-service/compare/2026.07.31.0...2026.08.03.0)

- - -

## 2026.07.31.0

### Features

- **connector:** Implement SetupMandate for tesouro ([#1910](https://github.com/juspay/connector-service/pull/1910)) ([`2e6ac00`](https://github.com/juspay/connector-service/commit/2e6ac009d26c25e14849f1ea8726f03eb347958f))

**Full Changelog:** [`2026.07.30.2...2026.07.31.0`](https://github.com/juspay/connector-service/compare/2026.07.30.2...2026.07.31.0)

- - -

## 2026.07.30.2

### Features

- **connector:** Add PaymentMethodService.Refresh (account updater) with Juspay card sync ([#2003](https://github.com/juspay/connector-service/pull/2003)) ([`fbd13a3`](https://github.com/juspay/connector-service/commit/fbd13a34b666f9ebddb3cfa96e9d43f4fe1bc547))

### Bug Fixes

- **connectors:** [tsys_transit] fix payment channel mapping during setup_mandate_data to authorize_data conversion ([#2025](https://github.com/juspay/connector-service/pull/2025)) ([`a354e5a`](https://github.com/juspay/connector-service/commit/a354e5a53bd04fa4fb391d2889ba99b659531fad))

**Full Changelog:** [`2026.07.30.1...2026.07.30.2`](https://github.com/juspay/connector-service/compare/2026.07.30.1...2026.07.30.2)

- - -

## 2026.07.30.1

### Features

- **core:** Unify connector URL resolution — superposition and connector-config override for all flows ([#2022](https://github.com/juspay/connector-service/pull/2022)) ([`d823d34`](https://github.com/juspay/connector-service/commit/d823d34537b49fc14c64bb9f17492a265c07e426))

**Full Changelog:** [`2026.07.30.0...2026.07.30.1`](https://github.com/juspay/connector-service/compare/2026.07.30.0...2026.07.30.1)

- - -

## 2026.07.30.0

### Features

- **airwallex:** Add 10 payment methods (Wallet, PayLater, BankTransfer, Skrill) + parity fixes ([#1812](https://github.com/juspay/connector-service/pull/1812)) ([`02e3be9`](https://github.com/juspay/connector-service/commit/02e3be933607f145c1d8c40758850aafed652e34))

### Bug Fixes

- **finix:** Surface authorize soft-declines as response.Err ([#17034](https://github.com/juspay/connector-service/pull/17034)) ([#1670](https://github.com/juspay/connector-service/pull/1670)) ([`76ebb5f`](https://github.com/juspay/connector-service/commit/76ebb5f5016d4ffc0a295ba920804feaf0fe1829))

**Full Changelog:** [`2026.07.28.0...2026.07.30.0`](https://github.com/juspay/connector-service/compare/2026.07.28.0...2026.07.30.0)

- - -

## 2026.07.28.0

### Features

- **adyen/repeat_payment:** Thread network_txn_link_id through RecurringPaymentServiceChargeResponse ([#1839](https://github.com/juspay/connector-service/pull/1839)) ([`a285b61`](https://github.com/juspay/connector-service/commit/a285b61d4a9f0952816c92cda7a45c148a3f5408))
- **connector:** [Datatrans]Implement mandates for ApplePay and GooglePay ([#2012](https://github.com/juspay/connector-service/pull/2012)) ([`088084e`](https://github.com/juspay/connector-service/commit/088084e9e2786387ec0fd2df05ae0f6f75c6db82))
- **kount:** Enrich pre_risk_check (Evaluate Order) response — full masked risk body in logs ([#2004](https://github.com/juspay/connector-service/pull/2004)) ([`a5cc8c4`](https://github.com/juspay/connector-service/commit/a5cc8c4c5cb403307983d0c1975265ed5649c651))

### Bug Fixes

- **proto:** Add connector_reference_id and fix misuse as merchant_*_id ([#1968](https://github.com/juspay/connector-service/pull/1968)) ([`9b57cf8`](https://github.com/juspay/connector-service/commit/9b57cf806c17ec4163537199caa4155f8e4e77bb))

**Full Changelog:** [`2026.07.27.1...2026.07.28.0`](https://github.com/juspay/connector-service/compare/2026.07.27.1...2026.07.28.0)

- - -

## 2026.07.27.1

### Bug Fixes

- **authorizedotnet/psync:** Keep prior data on E00053/E00104 instead of erroring ([#1678](https://github.com/juspay/connector-service/pull/1678)) ([`8136a33`](https://github.com/juspay/connector-service/commit/8136a338e3293746e1ac3040355431f03fe72405))
- **connector:** [NMI] report Unspecified status when psync finds no transaction ([#1923](https://github.com/juspay/connector-service/pull/1923)) ([`5f90a73`](https://github.com/juspay/connector-service/commit/5f90a7311218ac3d4e34539d1aa4a77886b7b2c5))
- **finix:**
  - Keep connector_response on failed Authorize/RepeatPayment ([#19724](https://github.com/juspay/connector-service/pull/19724)) ([#1938](https://github.com/juspay/connector-service/pull/1938)) ([`a69a74d`](https://github.com/juspay/connector-service/commit/a69a74df837673b7a28296c3098a63bc995fe005))
  - Match HS reason:None on RepeatPayment failure_message errors ([#1851](https://github.com/juspay/connector-service/pull/1851)) ([`fe3ad2f`](https://github.com/juspay/connector-service/commit/fe3ad2fd30c05ba1519d046467b31aa0b72233cd))
  - Match hyperswitch repeat_payment request fields in shadow validation ([#1588](https://github.com/juspay/connector-service/pull/1588)) ([`101baec`](https://github.com/juspay/connector-service/commit/101baec6b78d87cfe86d630d3476b822832d60ae))
  - Emit card_brand/card_type/additional_data/merchant_identity/third_party_token on payment instrument ([#1589](https://github.com/juspay/connector-service/pull/1589)) ([`28ee8dd`](https://github.com/juspay/connector-service/commit/28ee8ddd702252ecf44ce206782cb145c4c943db))
- **fiservcommercehub:** Include card CVC in RSA encryption block for card payments ([#2009](https://github.com/juspay/connector-service/pull/2009)) ([`92a4c48`](https://github.com/juspay/connector-service/commit/92a4c48426f200cbf4e14de2a4b74dc7f68b9e82))
- **redsys:** Emit failure status on pre_authenticate error envelope (cloud#17027) ([#1664](https://github.com/juspay/connector-service/pull/1664)) ([`de2f5f0`](https://github.com/juspay/connector-service/commit/de2f5f06903ff9020305697380664826c958e423))

**Full Changelog:** [`2026.07.27.0...2026.07.27.1`](https://github.com/juspay/connector-service/compare/2026.07.27.0...2026.07.27.1)

- - -

## 2026.07.27.0

### Features

- **connector:** [Datatrans] Add support for Applepay and Googlepay ([#2007](https://github.com/juspay/connector-service/pull/2007)) ([`8e097d5`](https://github.com/juspay/connector-service/commit/8e097d500295eb5d278955f54e1136e384175ada))
- [interpayments] add surcharge wave flag to calculate surcharge request ([#2006](https://github.com/juspay/connector-service/pull/2006)) ([`300da76`](https://github.com/juspay/connector-service/commit/300da769ba2ddd03b3522dd3b36a4d7e83025b2e))
- [tsystransit] add support for ecommerce ([#1942](https://github.com/juspay/connector-service/pull/1942)) ([`f065deb`](https://github.com/juspay/connector-service/commit/f065deb064f4b14bde664e3eea439497b5e569db))

**Full Changelog:** [`2026.07.24.1...2026.07.27.0`](https://github.com/juspay/connector-service/compare/2026.07.24.1...2026.07.27.0)

- - -

## 2026.07.24.1

### Features

- **connector:** Add raw connector status to payment responses ([#1993](https://github.com/juspay/connector-service/pull/1993)) ([`04a4f52`](https://github.com/juspay/connector-service/commit/04a4f52ca0d96f54bc4eaa5dd7ea0820b48fb511))

### Bug Fixes

- **authorizedotnet:** Sort userField metadata keys alphabetically ([#1843](https://github.com/juspay/connector-service/pull/1843)) ([`3f9b52d`](https://github.com/juspay/connector-service/commit/3f9b52dba564cded2ac91a0478c087118704dcd2))
- **connector:** Pass resource id field in Redsys Pre Authenticate response ([#2000](https://github.com/juspay/connector-service/pull/2000)) ([`0ffead4`](https://github.com/juspay/connector-service/commit/0ffead43c8d27ea4257e3740eaee9e6e82507461))
- **twoc_twop_paco:** Correct refund status mapping against 2c2p docs ([#2005](https://github.com/juspay/connector-service/pull/2005)) ([`ccb772b`](https://github.com/juspay/connector-service/commit/ccb772bc21e65b4fb76ca7138f5bc4a63b0d4ec2))

**Full Changelog:** [`2026.07.24.0...2026.07.24.1`](https://github.com/juspay/connector-service/compare/2026.07.24.0...2026.07.24.1)

- - -

## 2026.07.24.0

### Features

- **framework:** Add Attempt Status mapping in Create connector customer response ([#1997](https://github.com/juspay/connector-service/pull/1997)) ([`b1f1da5`](https://github.com/juspay/connector-service/commit/b1f1da50f8fcac6e49339de153b85b6585e5ad63))

### Miscellaneous Tasks

- Npm release use oidc ([#1998](https://github.com/juspay/connector-service/pull/1998)) ([`17c57f0`](https://github.com/juspay/connector-service/commit/17c57f0711328b807aa4f9765d45577bdd34dc9c))

**Full Changelog:** [`2026.07.23.1...2026.07.24.0`](https://github.com/juspay/connector-service/compare/2026.07.23.1...2026.07.24.0)

- - -

## 2026.07.23.1

### Miscellaneous Tasks

- **ci:** Release pipeline fix ([#1996](https://github.com/juspay/connector-service/pull/1996)) ([`324d3e5`](https://github.com/juspay/connector-service/commit/324d3e559f893e322461f38b22c741c62bee9218))

**Full Changelog:** [`2026.07.23.0...2026.07.23.1`](https://github.com/juspay/connector-service/compare/2026.07.23.0...2026.07.23.1)

- - -

## 2026.07.23.0

### Features

- **connector:** [Givepayments] Implement Cards One-Off and Mandates Flow ([#1873](https://github.com/juspay/connector-service/pull/1873)) ([`9be74ed`](https://github.com/juspay/connector-service/commit/9be74ed6176683a9804bcf64d66da324497b95c2))
- **paysafe:** Apple Pay / Google Pay recurring + encrypted GPay passthrough ([#1986](https://github.com/juspay/connector-service/pull/1986)) ([`3792ff4`](https://github.com/juspay/connector-service/commit/3792ff47dcb323b189355c66787b1950fc5d908e))

### Bug Fixes

- **redsys:** Populate Err.reason in (pre)authenticate to match hyperswitch ([#17018](https://github.com/juspay/connector-service/pull/17018)) ([#1671](https://github.com/juspay/connector-service/pull/1671)) ([`611813c`](https://github.com/juspay/connector-service/commit/611813c201bfcaf2f3fb171a6f25ab39bf342cc0))

**Full Changelog:** [`2026.07.22.1...2026.07.23.0`](https://github.com/juspay/connector-service/compare/2026.07.22.1...2026.07.23.0)

- - -

## 2026.07.22.1

### Miscellaneous Tasks

- **twoc_twop_paco:** Log pre-encoding request body at info level ([#1992](https://github.com/juspay/connector-service/pull/1992)) ([`d4e7dd1`](https://github.com/juspay/connector-service/commit/d4e7dd167a9ac44b95a3eafe18b34d7a6ae0a202))

**Full Changelog:** [`2026.07.22.0...2026.07.22.1`](https://github.com/juspay/connector-service/compare/2026.07.22.0...2026.07.22.1)

- - -

## 2026.07.22.0

### Features

- **logs:** Log decrypted request body for raw_bytes connector ([#1987](https://github.com/juspay/connector-service/pull/1987)) ([`102f227`](https://github.com/juspay/connector-service/commit/102f227c1119c8db3c406b575a989db739924aa2))

**Full Changelog:** [`2026.07.21.2...2026.07.22.0`](https://github.com/juspay/connector-service/compare/2026.07.21.2...2026.07.22.0)

- - -

## 2026.07.21.2

### Features

- **connector:**
  - Added `capture_delay_hours` in Adyen RepeatPayment and SetupMandate request ([#1974](https://github.com/juspay/connector-service/pull/1974)) ([`9c61298`](https://github.com/juspay/connector-service/commit/9c612985cd847fc003987d3ac3e0d55f591f6253))
  - Added `on_behalf_of` field in Stripe Authorize, SetupMandate & RepeatPayment flow ([#1972](https://github.com/juspay/connector-service/pull/1972)) ([`72750ad`](https://github.com/juspay/connector-service/commit/72750adfccf0a6b9cead13188afae50141ca166c))

### Bug Fixes

- **connector:** 2c2p_paco fix superposition url ([#1981](https://github.com/juspay/connector-service/pull/1981)) ([`5c363ce`](https://github.com/juspay/connector-service/commit/5c363ce3fd01ae027f7f608965e9eee2d2b3f992))
- **ppro:** Use customer_id instead of connector_customer_id for merch… ([#1979](https://github.com/juspay/connector-service/pull/1979)) ([`3df06f3`](https://github.com/juspay/connector-service/commit/3df06f345b274bd612acabcf5dfb19dc3ec4ba76))

**Full Changelog:** [`2026.07.21.1...2026.07.21.2`](https://github.com/juspay/connector-service/compare/2026.07.21.1...2026.07.21.2)

- - -

## 2026.07.21.1

### Miscellaneous Tasks

- **ci:** Pipeline changes ([#1973](https://github.com/juspay/connector-service/pull/1973)) ([`6d607aa`](https://github.com/juspay/connector-service/commit/6d607aa09e6a776ace3558f2c98c18bdc941e18b))

**Full Changelog:** [`2026.07.21.0...2026.07.21.1`](https://github.com/juspay/connector-service/compare/2026.07.21.0...2026.07.21.1)

- - -

## 2026.07.21.0

### Features

- **http:** Add revoke-mandate support for rest ([#1945](https://github.com/juspay/connector-service/pull/1945)) ([`81a7841`](https://github.com/juspay/connector-service/commit/81a7841e0674b8887c30a02359f15fa59301abe5))
- **paysafe:** Connector-native Card 3DS; prove Card no-3DS + Google Pay E2E ([#1952](https://github.com/juspay/connector-service/pull/1952)) ([`40e5644`](https://github.com/juspay/connector-service/commit/40e5644a514d2a3514995f5c4d573c94e540d130))
- **proto:** Add authenticator connector support and bank account payment method details ([#1951](https://github.com/juspay/connector-service/pull/1951)) ([`d67d1b1`](https://github.com/juspay/connector-service/commit/d67d1b14fe623c18f7da5aa7c81a7ac36caeec9e))

### Bug Fixes

- **connector:** Added stripe moto flag in Authorize, RepeatPayment & SetupMandate request ([#1961](https://github.com/juspay/connector-service/pull/1961)) ([`de0efe6`](https://github.com/juspay/connector-service/commit/de0efe6c293225ef7500f496716b386bd3f0efe2))

**Full Changelog:** [`2026.07.20.0...2026.07.21.0`](https://github.com/juspay/connector-service/compare/2026.07.20.0...2026.07.21.0)

- - -

## 2026.07.20.0

### Features

- **composite:** Added Composite Device Data Collection Flow ([#1921](https://github.com/juspay/connector-service/pull/1921)) ([`0b83ba8`](https://github.com/juspay/connector-service/commit/0b83ba89b9de8acba0306d2262bd231d55cfb84d))
- **connector:** Added new connector glomopay ([#1944](https://github.com/juspay/connector-service/pull/1944)) ([`b07af7d`](https://github.com/juspay/connector-service/commit/b07af7d9dac271de729548e74217ddcf895c602b))

**Full Changelog:** [`2026.07.17.0...2026.07.20.0`](https://github.com/juspay/connector-service/compare/2026.07.17.0...2026.07.20.0)

- - -

## 2026.07.17.0

### Features

- **payment-methods:** Add CardWithNoCvc payment method type ([#1953](https://github.com/juspay/connector-service/pull/1953)) ([`c0b628a`](https://github.com/juspay/connector-service/commit/c0b628a1612a790415cd3ada05cd7c0593973d61))

**Full Changelog:** [`2026.07.16.2...2026.07.17.0`](https://github.com/juspay/connector-service/compare/2026.07.16.2...2026.07.17.0)

- - -

## 2026.07.16.2

### Features

- **proto:** Add RawConnectorStatus for connector code/message/reason ([#1948](https://github.com/juspay/connector-service/pull/1948)) ([`50d6746`](https://github.com/juspay/connector-service/commit/50d67466246889977756ff7ab26d9c6e386cca7b))

### Bug Fixes

- **tsys_transit:** Don't store network transaction id as a connector_mandate_id (PSP token) ([#1956](https://github.com/juspay/connector-service/pull/1956)) ([`8d7f843`](https://github.com/juspay/connector-service/commit/8d7f8431b5690bf0653352bdf41110acf2536400))

### Refactors

- **grpc:** Convert handler errors to tonic::Status inside the logging wrapper ([#1881](https://github.com/juspay/connector-service/pull/1881)) ([`69d78f4`](https://github.com/juspay/connector-service/commit/69d78f49416c8ecc98a8a2face54993b1e1ff768))

**Full Changelog:** [`2026.07.16.1...2026.07.16.2`](https://github.com/juspay/connector-service/compare/2026.07.16.1...2026.07.16.2)

- - -

## 2026.07.16.1

### Features

- **connector:** PayPal recurring parity (SetupMandate + RepeatPayment) for Card + Wallet ([#1811](https://github.com/juspay/connector-service/pull/1811)) ([`f366c2d`](https://github.com/juspay/connector-service/commit/f366c2d49d61b43545514da1afb25b33358a8af0))

### Bug Fixes

- **Connector:** [iMerchant Solutions] Make Google Pay Cryptogram/ECI Optional And Apple Pay ECI Optional ([#1947](https://github.com/juspay/connector-service/pull/1947)) ([`900eedc`](https://github.com/juspay/connector-service/commit/900eedce678b2d4bd9dac8eb7868b3bfc028bdab))

**Full Changelog:** [`2026.07.16.0...2026.07.16.1`](https://github.com/juspay/connector-service/compare/2026.07.16.0...2026.07.16.1)

- - -

## 2026.07.16.0

### Features

- **connector:** [absa_sanlam] Add payment flow tests for absa_sanlam ([#1855](https://github.com/juspay/connector-service/pull/1855)) ([`fb810e3`](https://github.com/juspay/connector-service/commit/fb810e36ba715ba84265daa5438f22f63e5605ab))
- **netcetera:** App-based 3DS (deviceChannel=01) over external vault ([#1950](https://github.com/juspay/connector-service/pull/1950)) ([`dcde731`](https://github.com/juspay/connector-service/commit/dcde73119a3b25b275eb68116417611d90e828a7))

### Bug Fixes

- **connector:** Checkout metadata parsing and `partner_merchant_identifier_details` field ([#1941](https://github.com/juspay/connector-service/pull/1941)) ([`f0e7f7d`](https://github.com/juspay/connector-service/commit/f0e7f7d82a841611cb91aa30624ab5d288e97fd6))

### Refactors

- **payments:** Add raw_connector_response to Capture, Reverse, SetupRecurring, and IncrementalAuth flows ([#1939](https://github.com/juspay/connector-service/pull/1939)) ([`b8a69d6`](https://github.com/juspay/connector-service/commit/b8a69d698f04fbd3b4af7c090d42496d62809a8d))

**Full Changelog:** [`2026.07.15.0...2026.07.16.0`](https://github.com/juspay/connector-service/compare/2026.07.15.0...2026.07.16.0)

- - -

## 2026.07.15.0

### Bug Fixes

- **tsys_transit:** Correct amount_captured for auth-only + valid voidReason on cancel ([#1936](https://github.com/juspay/connector-service/pull/1936)) ([`1d7b327`](https://github.com/juspay/connector-service/commit/1d7b327413a0caf93c6fd80a4b904710e9aa7748))

**Full Changelog:** [`2026.07.14.1...2026.07.15.0`](https://github.com/juspay/connector-service/compare/2026.07.14.1...2026.07.15.0)

- - -

## 2026.07.14.1

### Features

- **connector:** [datatrans] Card 3DS + Recurring (SetupMandate + MIT) to HS Direct parity ([#1935](https://github.com/juspay/connector-service/pull/1935)) ([`ed008b3`](https://github.com/juspay/connector-service/commit/ed008b35189fdf02918050b343026639a5d68cec))

**Full Changelog:** [`2026.07.14.0...2026.07.14.1`](https://github.com/juspay/connector-service/compare/2026.07.14.0...2026.07.14.1)

- - -

## 2026.07.14.0

### Bug Fixes

- **cybersource:** Set MIT initiator for repeat_payment ConnectorMandateId (shadow diff #17471) ([#1805](https://github.com/juspay/connector-service/pull/1805)) ([`44792c2`](https://github.com/juspay/connector-service/commit/44792c24793aafbf4276c58852e03e6ae6436ceb))

**Full Changelog:** [`2026.07.13.0...2026.07.14.0`](https://github.com/juspay/connector-service/compare/2026.07.13.0...2026.07.14.0)

- - -

## 2026.07.13.0

### Features

- **framework:** Mapped issuer_details field between domain and proto ([#1883](https://github.com/juspay/connector-service/pull/1883)) ([`534add4`](https://github.com/juspay/connector-service/commit/534add411dcb59da8d41660699d764b13b292dcf))

**Full Changelog:** [`2026.07.10.1...2026.07.13.0`](https://github.com/juspay/connector-service/compare/2026.07.10.1...2026.07.13.0)

- - -

## 2026.07.10.1

### Features

- **cybersource:** Emit consumerAuthenticationInformation in SetupMandate + Authorize ([#1594](https://github.com/juspay/connector-service/pull/1594)) ([`bfb78ae`](https://github.com/juspay/connector-service/commit/bfb78aeb39255f67601678973c6a1595d26c68b9))

**Full Changelog:** [`2026.07.10.0...2026.07.10.1`](https://github.com/juspay/connector-service/compare/2026.07.10.0...2026.07.10.1)

- - -

## 2026.07.10.0

### Bug Fixes

- **clippy:** Resolve rust 1.97 clippy lints across the workspace ([#1862](https://github.com/juspay/connector-service/pull/1862)) ([`a776b05`](https://github.com/juspay/connector-service/commit/a776b054e36ea46520a1d084b3155d05ece07ddc))
- **jpmorgan:** Make merchant_purchase_description / softMerchant optional ([#1818](https://github.com/juspay/connector-service/pull/1818)) ([`f614196`](https://github.com/juspay/connector-service/commit/f614196634eceb16489d189fcb995a1425446f8d))
- **payload:** Include description in card authorize request body ([#18038](https://github.com/juspay/connector-service/pull/18038)) ([#1842](https://github.com/juspay/connector-service/pull/1842)) ([`cb6fe41`](https://github.com/juspay/connector-service/commit/cb6fe415bdf06228d99b473334d70792a3463c2e))
- **sdk:** Remove removed baseUrl option from JS smoke-test tsconfig ([#1857](https://github.com/juspay/connector-service/pull/1857)) ([`c0f8e5e`](https://github.com/juspay/connector-service/commit/c0f8e5e35c2262e558e036605ad85e32267d19cb))

**Full Changelog:** [`2026.07.09.1...2026.07.10.0`](https://github.com/juspay/connector-service/compare/2026.07.09.1...2026.07.10.0)

- - -

## 2026.07.09.1

### Features

- **netcetera:** External 3DS (EMVCo) connector for VGS external-vaul… ([#1788](https://github.com/juspay/connector-service/pull/1788)) ([`4dd9850`](https://github.com/juspay/connector-service/commit/4dd9850d8adb427b700b03ae68c074f517ead8d2))

**Full Changelog:** [`2026.07.09.0...2026.07.09.1`](https://github.com/juspay/connector-service/compare/2026.07.09.0...2026.07.09.1)

- - -

## 2026.07.09.0

### Bug Fixes

- **connector:** Novalnet request parity fix ([#1846](https://github.com/juspay/connector-service/pull/1846)) ([`3fe29fc`](https://github.com/juspay/connector-service/commit/3fe29fc7d526a0d880a216b641e61c01ea779711))

**Full Changelog:** [`2026.07.08.1...2026.07.09.0`](https://github.com/juspay/connector-service/compare/2026.07.08.1...2026.07.09.0)

- - -

## 2026.07.08.1

### Features

- **connector:**
  - [Itaubank] add merchant-authentication (access token) flow to payout connector ([#1806](https://github.com/juspay/connector-service/pull/1806)) ([`65e9103`](https://github.com/juspay/connector-service/commit/65e91039b89d188e5625784b6dda17c9c8d03c49))
  - Implement Finix incoming webhooks in UCS ([#1795](https://github.com/juspay/connector-service/pull/1795)) ([`95d77b4`](https://github.com/juspay/connector-service/commit/95d77b464bd3b46dc58f5b3dda4b019babdc0520))
  - Implement nmi incoming webhooks in UCS ([#1793](https://github.com/juspay/connector-service/pull/1793)) ([`e38888b`](https://github.com/juspay/connector-service/commit/e38888b7e9e77aa0170b543b00cacb59e5ada7e3))
- **paysafe:** Add Skrill, Apple Pay, Interac, Paysafecard + card recurring MIT fix ([#1779](https://github.com/juspay/connector-service/pull/1779)) ([`332c38e`](https://github.com/juspay/connector-service/commit/332c38e3f95c391b284cadc39fb0733af25147dc))

**Full Changelog:** [`2026.07.08.0...2026.07.08.1`](https://github.com/juspay/connector-service/compare/2026.07.08.0...2026.07.08.1)

- - -

## 2026.07.08.0

### Features

- **flywire:**
  - Redirect payer on failed checkout_session event ([#1841](https://github.com/juspay/connector-service/pull/1841)) ([`c21e9f5`](https://github.com/juspay/connector-service/commit/c21e9f5c1dff06cf905883194611b12f21a9ff36))
  - Add nested education_data (student details) to DomainData ([#1820](https://github.com/juspay/connector-service/pull/1820)) ([`5757dbf`](https://github.com/juspay/connector-service/commit/5757dbf33f54f168b79958dc8ddd3467d55c50da))

### Bug Fixes

- **adyen:** Add deserialization resilience for unknown connector response values ([#1835](https://github.com/juspay/connector-service/pull/1835)) ([`6459ee5`](https://github.com/juspay/connector-service/commit/6459ee5a6bf107622f46ee202f0dee35bf8856ae))

**Full Changelog:** [`2026.07.07.2...2026.07.08.0`](https://github.com/juspay/connector-service/compare/2026.07.07.2...2026.07.08.0)

- - -

## 2026.07.07.2

### Features

- **framework:** Added transaction_link_id support for mandate flows ([#1746](https://github.com/juspay/connector-service/pull/1746)) ([`48d36cf`](https://github.com/juspay/connector-service/commit/48d36cf858003a8f216fa6895f2b8507a32527d8))

### Bug Fixes

- Commercehub Authcode and 2xx error msg fixes ([#1815](https://github.com/juspay/connector-service/pull/1815)) ([`721f52b`](https://github.com/juspay/connector-service/commit/721f52b5a048ea349fd5b73a0cfa71a88db14a53))

**Full Changelog:** [`2026.07.07.1...2026.07.07.2`](https://github.com/juspay/connector-service/compare/2026.07.07.1...2026.07.07.2)

- - -

## 2026.07.07.1

### Bug Fixes

- **twoc_twop_paco:** Require complete billing address for airline data ([#1834](https://github.com/juspay/connector-service/pull/1834)) ([`658e306`](https://github.com/juspay/connector-service/commit/658e30618bec793eb47a2b55dd96e664267afb62))
- **types:** Map DuitNow payment method type ([#1823](https://github.com/juspay/connector-service/pull/1823)) ([`14cbfa2`](https://github.com/juspay/connector-service/commit/14cbfa25fa27b45159ff721361c39965dd5d7d3a))

**Full Changelog:** [`2026.07.07.0...2026.07.07.1`](https://github.com/juspay/connector-service/compare/2026.07.07.0...2026.07.07.1)

- - -

## 2026.07.07.0

### Refactors

- **frm/kount:** Promote mandate_details + MandateStatus enum, drop deprecated fields ([#1817](https://github.com/juspay/connector-service/pull/1817)) ([`a54817b`](https://github.com/juspay/connector-service/commit/a54817b39c065cb49daa0dd9ff81752fc6889fc6))

**Full Changelog:** [`2026.07.06.1...2026.07.07.0`](https://github.com/juspay/connector-service/compare/2026.07.06.1...2026.07.07.0)

- - -

## 2026.07.06.1

### Features

- **connector:** Implement Stripe incoming webhooks in UCS (#17452, #17453) ([#1777](https://github.com/juspay/connector-service/pull/1777)) ([`94f607a`](https://github.com/juspay/connector-service/commit/94f607add1f697f3c692fe11d65c02c3e586b57e))

### Bug Fixes

- **twoc_twop_paco:** Drop airline data when billing address is absent ([#1813](https://github.com/juspay/connector-service/pull/1813)) ([`253b3ed`](https://github.com/juspay/connector-service/commit/253b3ed754a06c0a3e13684ed9c3da2edf0b9931))

**Full Changelog:** [`2026.07.06.0...2026.07.06.1`](https://github.com/juspay/connector-service/compare/2026.07.06.0...2026.07.06.1)

- - -

## 2026.07.06.0

### Features

- **twoc_twop_paco:** Require billing address when airline data is present ([#1810](https://github.com/juspay/connector-service/pull/1810)) ([`6805288`](https://github.com/juspay/connector-service/commit/6805288cff3d88ffbbbb82bf7f1773f4e45ccced))

### Bug Fixes

- **tamara:** Converting minor_to_major_units ([#1808](https://github.com/juspay/connector-service/pull/1808)) ([`32d9640`](https://github.com/juspay/connector-service/commit/32d9640da5e49809a6d67d76c205aa2ac4ca092b))

**Full Changelog:** [`2026.07.03.1...2026.07.06.0`](https://github.com/juspay/connector-service/compare/2026.07.03.1...2026.07.06.0)

- - -

## 2026.07.03.1

### Features

- **pma:** Thread webhook_url through PaymentMethodAuthenticationService ([#1809](https://github.com/juspay/connector-service/pull/1809)) ([`4d6b5b7`](https://github.com/juspay/connector-service/commit/4d6b5b7609f9be2ec92f7275cd1fe9d4cfc439b7))

### Bug Fixes

- **cybersource:** Parse 5xx server-error body on UCS authorize ([#17186](https://github.com/juspay/connector-service/pull/17186)) ([#1736](https://github.com/juspay/connector-service/pull/1736)) ([`fd5ce4e`](https://github.com/juspay/connector-service/commit/fd5ce4ed0976ceac551c473dace6b21a317b3434))

**Full Changelog:** [`2026.07.03.0...2026.07.03.1`](https://github.com/juspay/connector-service/compare/2026.07.03.0...2026.07.03.1)

- - -

## 2026.07.03.0

### Features

- **KOUNT:** Enrich Evaluate/Update Order (merchant, recurring, paymentToken, device-session) ([#1789](https://github.com/juspay/connector-service/pull/1789)) ([`b4feaef`](https://github.com/juspay/connector-service/commit/b4feaef134c54ab8c9e71025121dc06662458fc8))
- **connector:**
  - Implement Authorize for affirm ([#1604](https://github.com/juspay/connector-service/pull/1604)) ([`71fe5bf`](https://github.com/juspay/connector-service/commit/71fe5bf1389ca0cbb16d4abc53e7f2b5031b1156))
  - [PPRO] add Afterpay and UPI Intent/QR support ([#1602](https://github.com/juspay/connector-service/pull/1602)) ([`a87df02`](https://github.com/juspay/connector-service/commit/a87df02cd5872c9109a1d3614305ce6ce89fd523))
  - Adds new connector integration Flywire ([#1486](https://github.com/juspay/connector-service/pull/1486)) ([`d0efc5e`](https://github.com/juspay/connector-service/commit/d0efc5e90c7aa267de44c36b53d9210c6462dc31))
- **observability:** UCS-internal processing latency metric (total − connector RTT) ([#1687](https://github.com/juspay/connector-service/pull/1687)) ([`a59e37b`](https://github.com/juspay/connector-service/commit/a59e37befde477261ddfaea0e16ded995938a095))

### Bug Fixes

- **connector:**
  - [absa_sanlam] Pass raw metadata in connector request ([#1794](https://github.com/juspay/connector-service/pull/1794)) ([`bf22314`](https://github.com/juspay/connector-service/commit/bf223146bf39ee374bb12a6ee47198a3a21127f7))
  - [Paypal] make order status optional in PSync to handle declined captures ([#1792](https://github.com/juspay/connector-service/pull/1792)) ([`f9de7e6`](https://github.com/juspay/connector-service/commit/f9de7e6faf667f05ef6e1d64dedea4d8ac25e3e6))

**Full Changelog:** [`2026.07.02.2...2026.07.03.0`](https://github.com/juspay/connector-service/compare/2026.07.02.2...2026.07.03.0)

- - -

## 2026.07.02.2

### Features

- **connector:** Implement Braintree incoming webhooks in UCS (#17454, #17455) ([#1778](https://github.com/juspay/connector-service/pull/1778)) ([`a3f444d`](https://github.com/juspay/connector-service/commit/a3f444d0f5efebcb6396b99f92dcd443df978f49))

### Refactors

- **tsys_transit:** Generic flow request building + MOTO cert fixes ([#1775](https://github.com/juspay/connector-service/pull/1775)) ([`7f4539e`](https://github.com/juspay/connector-service/commit/7f4539e20292775350955a3b213bd71453149c26))

**Full Changelog:** [`2026.07.02.1...2026.07.02.2`](https://github.com/juspay/connector-service/compare/2026.07.02.1...2026.07.02.2)

- - -

## 2026.07.02.1

### Features

- **connector:** 2c2p paco emit settlement_status on PSync; fix void status reporting ([#1754](https://github.com/juspay/connector-service/pull/1754)) ([`79c3135`](https://github.com/juspay/connector-service/commit/79c3135b1db9a0ad02f2ced41d4419c965fef2b4))

### Bug Fixes

- **connector:** Stripe response diff parity in capture and void flow ([#1785](https://github.com/juspay/connector-service/pull/1785)) ([`65ee36a`](https://github.com/juspay/connector-service/commit/65ee36a17a7fc36e98049adc09d09ed7d149ebc9))

**Full Changelog:** [`2026.07.02.0...2026.07.02.1`](https://github.com/juspay/connector-service/compare/2026.07.02.0...2026.07.02.1)

- - -

## 2026.07.02.0

### Bug Fixes

- **connector:** [Trustly] add payout webhook classification using messageID ([#1503](https://github.com/juspay/connector-service/pull/1503)) ([`68e041e`](https://github.com/juspay/connector-service/commit/68e041e79c018c964ae3634cd863cc4183bd7a5e))

**Full Changelog:** [`2026.07.01.1...2026.07.02.0`](https://github.com/juspay/connector-service/compare/2026.07.01.1...2026.07.02.0)

- - -

## 2026.07.01.1

### Bug Fixes

- **cybersource:** MerchantDefinedInformation label + metadata key ordering to match Direct gateway ([#1740](https://github.com/juspay/connector-service/pull/1740)) ([`552e9b8`](https://github.com/juspay/connector-service/commit/552e9b8c7c68bb14daeaabee410fd9d1f4013df8))

**Full Changelog:** [`2026.07.01.0...2026.07.01.1`](https://github.com/juspay/connector-service/compare/2026.07.01.0...2026.07.01.1)

- - -

## 2026.07.01.0

### Features

- **connector:** [barclaycard] add ApplePay/GooglePay wallets + 3DS card authentication ([#1599](https://github.com/juspay/connector-service/pull/1599)) ([`a40565d`](https://github.com/juspay/connector-service/commit/a40565d7af9825aff61324176af6814dd8aa8f70))

### Bug Fixes

- **nmi:** Map customer_vault_id to mandate_reference on repeat_payment response ([#1679](https://github.com/juspay/connector-service/pull/1679)) ([`26fc2f3`](https://github.com/juspay/connector-service/commit/26fc2f3d0cc3c128a9619a9d1f9fbf701f91c45a))

### Documentation

- **medusa:** Update connector support matrix (Mollie, Authorize.Net) ([#1758](https://github.com/juspay/connector-service/pull/1758)) ([`9e7ddf1`](https://github.com/juspay/connector-service/commit/9e7ddf19b7c6f77ec5ac402cefdc881da47c7c1d))

**Full Changelog:** [`2026.06.30.2...2026.07.01.0`](https://github.com/juspay/connector-service/compare/2026.06.30.2...2026.07.01.0)

- - -

## 2026.06.30.2

### Features

- **connector:** 2c2p paco address, typed airline data, full raw response ([#1574](https://github.com/juspay/connector-service/pull/1574)) ([`481bcd1`](https://github.com/juspay/connector-service/commit/481bcd1e363e15d157f1b3ae0c499d7df9ea50c8))

### Bug Fixes

- **braintree:** Send paymentInitiator on repeat_payment to match Hyperswitch ([#1684](https://github.com/juspay/connector-service/pull/1684)) ([`9673019`](https://github.com/juspay/connector-service/commit/9673019efbe01c265f9c6679cb518c6f95725233))
- **core:** Add ServerAuthentication support to FRM and payout connector ([#1757](https://github.com/juspay/connector-service/pull/1757)) ([`fc608eb`](https://github.com/juspay/connector-service/commit/fc608ebeb1a89634a34499854a474b58bfd19891))
- **nmi:**
  - Map declined/errored authorize response to Err (issue #17004) ([#1630](https://github.com/juspay/connector-service/pull/1630)) ([`4e23444`](https://github.com/juspay/connector-service/commit/4e2344442b8b1fc7e73ca24b590fbdaea5974fc6))
  - Send email and shipping address on repeat_payment (MIT) ([#1682](https://github.com/juspay/connector-service/pull/1682)) ([`dab4b83`](https://github.com/juspay/connector-service/commit/dab4b8359ddc976efd900a601335e82e221f181b))

**Full Changelog:** [`2026.06.30.1...2026.06.30.2`](https://github.com/juspay/connector-service/compare/2026.06.30.1...2026.06.30.2)

- - -

## 2026.06.30.1

### Features

- **proto:** Migrate MandateAmountData.amount to Money type ([#1708](https://github.com/juspay/connector-service/pull/1708)) ([`b39f8ea`](https://github.com/juspay/connector-service/commit/b39f8ea7083754ed51c73dbfce797f584600d7a6))
- **tamara:** Tamara payment method ([#1681](https://github.com/juspay/connector-service/pull/1681)) ([`35b5409`](https://github.com/juspay/connector-service/commit/35b54099190b09b20c8cbb61983b99e3752fc610))

**Full Changelog:** [`2026.06.30.0...2026.06.30.1`](https://github.com/juspay/connector-service/compare/2026.06.30.0...2026.06.30.1)

- - -

## 2026.06.30.0

### Miscellaneous Tasks

- Update the blog ([#1755](https://github.com/juspay/connector-service/pull/1755)) ([`eeebeb8`](https://github.com/juspay/connector-service/commit/eeebeb8a504d8075aec68b68b6c704e1cdfcd5a6))

**Full Changelog:** [`2026.06.29.0...2026.06.30.0`](https://github.com/juspay/connector-service/compare/2026.06.29.0...2026.06.30.0)

- - -

## 2026.06.29.0

### Features

- **medusa:**
  - Add Authorize.Net (raw-card) checkout to the test plugin ([#1617](https://github.com/juspay/connector-service/pull/1617)) ([`589bfc6`](https://github.com/juspay/connector-service/commit/589bfc60f11b5f0519cef6f4060d29c03a5f0213))
  - Add Cybersource Flex Microform checkout to the test plugin ([#1614](https://github.com/juspay/connector-service/pull/1614)) ([`b473e1c`](https://github.com/juspay/connector-service/commit/b473e1c43c0f5e8fff1cc3684acca034a6394064))

### Bug Fixes

- **cybersource:** Preserve Flex target origin port ([#1744](https://github.com/juspay/connector-service/pull/1744)) ([`2d4be0a`](https://github.com/juspay/connector-service/commit/2d4be0a340335028e543975257b3b455b6ad5f3b))
- **nexixpay:** PSync router-data parity (resource_id, connector_metadata, mandate_reference) [#16983] ([#1673](https://github.com/juspay/connector-service/pull/1673)) ([`5dec794`](https://github.com/juspay/connector-service/commit/5dec794307fec1d88555f447a6df2d2135b60d4f))

### Miscellaneous Tasks

- **docs:** Payment status blog ([#1745](https://github.com/juspay/connector-service/pull/1745)) ([`447804a`](https://github.com/juspay/connector-service/commit/447804a9c4b99e82fed1b112d9668742c7f46e1f))

**Full Changelog:** [`2026.06.26.0...2026.06.29.0`](https://github.com/juspay/connector-service/compare/2026.06.26.0...2026.06.29.0)

- - -

## 2026.06.26.0

### Features

- **connector:** [iMerchant Solutions] Add Google Pay and Apple Pay Pre-Decrypt Flows ([#1505](https://github.com/juspay/connector-service/pull/1505)) ([`c417c0e`](https://github.com/juspay/connector-service/commit/c417c0edde6efd1877a411a50fff96194edaca17))

**Full Changelog:** [`2026.06.25.0...2026.06.26.0`](https://github.com/juspay/connector-service/compare/2026.06.25.0...2026.06.26.0)

- - -

## 2026.06.25.0

### Features

- **observability:** Structured error attribution and execution_mode for UCS error alerting ([#1667](https://github.com/juspay/connector-service/pull/1667)) ([`1a6972a`](https://github.com/juspay/connector-service/commit/1a6972a305e01fadc79bb3475ee01f572581346a))

### Bug Fixes

- **external-services:** Bound outbound connector API calls with a request timeout ([#1580](https://github.com/juspay/connector-service/pull/1580)) ([`0061336`](https://github.com/juspay/connector-service/commit/0061336f13f18c0abb739a56e705f39e75661cc2))

### Miscellaneous Tasks

- Propagate connector-request-Kafka feature to external-services ([#1672](https://github.com/juspay/connector-service/pull/1672)) ([`6aaa238`](https://github.com/juspay/connector-service/commit/6aaa238f3004876b9e2c244943de00d6e1c4f5cf))

**Full Changelog:** [`2026.06.24.1...2026.06.25.0`](https://github.com/juspay/connector-service/compare/2026.06.24.1...2026.06.25.0)

- - -

## 2026.06.24.1

### Features

- **events:** Route connector and inbound events to separate topics ([#1501](https://github.com/juspay/connector-service/pull/1501)) ([`f0892f6`](https://github.com/juspay/connector-service/commit/f0892f6bdaca0dc20be0bf65b5cc1d448587fe08))
- **medusa:** Add Klarna (Pay later) via Mollie ([#1622](https://github.com/juspay/connector-service/pull/1622)) ([`41b9e0a`](https://github.com/juspay/connector-service/commit/41b9e0aa7b69116d5cacf90a5646c82449a09dbf))

### Bug Fixes

- **authorizedotnet/psync:** Map FDSPendingReview to Unresolved ([#1211](https://github.com/juspay/connector-service/pull/1211)) ([`fb90fca`](https://github.com/juspay/connector-service/commit/fb90fca11ad519d4419f6a804d0b2dfbeeb2c5ee))
- **connector:** Mirror hyperswitch DLOCAL for OXXO + Card ([#1610](https://github.com/juspay/connector-service/pull/1610)) ([`92760b4`](https://github.com/juspay/connector-service/commit/92760b4c29081ae079c2ce181346a86004944f8b))
- **cybersource:** Use Flex Microform clientVersion v2.0 ([#1613](https://github.com/juspay/connector-service/pull/1613)) ([`6d88bdf`](https://github.com/juspay/connector-service/commit/6d88bdfd520e5976b1f29cc0d94079b82dbe7972))

**Full Changelog:** [`2026.06.24.0...2026.06.24.1`](https://github.com/juspay/connector-service/compare/2026.06.24.0...2026.06.24.1)

- - -

## 2026.06.24.0

### Features

- **connector:**
  - Implement Authorize for mollie klarna ([#1579](https://github.com/juspay/connector-service/pull/1579)) ([`2741410`](https://github.com/juspay/connector-service/commit/274141004bc922b5a6bb4585e3390908d4e864d6))
  - Add Kount FRM connector (DDC + Evaluate/Update Order) ([#1584](https://github.com/juspay/connector-service/pull/1584)) ([`a2186ce`](https://github.com/juspay/connector-service/commit/a2186cea7b58adba3b39946a83180d8055b5e636))
- **core:** Add Fraud and risk management core changes ([#1573](https://github.com/juspay/connector-service/pull/1573)) ([`bf5566d`](https://github.com/juspay/connector-service/commit/bf5566db5cfda91c5b9bda1aaa20eb284400111c))

### Bug Fixes

- **payload:** Serialize amount as string and emit processing_id on repeat_payment ([#1593](https://github.com/juspay/connector-service/pull/1593)) ([`f223469`](https://github.com/juspay/connector-service/commit/f2234695ac60f17d94068c7dc6f9c6a9fb383737))

**Full Changelog:** [`2026.06.23.1...2026.06.24.0`](https://github.com/juspay/connector-service/compare/2026.06.23.1...2026.06.24.0)

- - -

## 2026.06.23.1

### Features

- **framework:** Added splits field in transaction response ([#1582](https://github.com/juspay/connector-service/pull/1582)) ([`5a61d2d`](https://github.com/juspay/connector-service/commit/5a61d2dde272376dc876f068c02644845ca81d9c))

**Full Changelog:** [`2026.06.23.0...2026.06.23.1`](https://github.com/juspay/connector-service/compare/2026.06.23.0...2026.06.23.1)

- - -

## 2026.06.23.0

### Features

- **connector:** 2c2p_paco address raw response ([#1583](https://github.com/juspay/connector-service/pull/1583)) ([`32b792c`](https://github.com/juspay/connector-service/commit/32b792cde690ede6f36dbb9c541f21886c878bf8))
- **core:** Add payment method eligibility flow ([#1511](https://github.com/juspay/connector-service/pull/1511)) ([`1351f63`](https://github.com/juspay/connector-service/commit/1351f63bae08ae787e0eb59d8789895814e4d8c8))

### Bug Fixes

- **payload:** Match hyperswitch request parity (string amount + ACH bank_debit fields) ([#1561](https://github.com/juspay/connector-service/pull/1561)) ([`230b8e4`](https://github.com/juspay/connector-service/commit/230b8e4854a628f8257c63e207c1dc69df0c9529))
- **ucs:** Populate amount in PaymentServiceAuthorizeResponse for integrity check ([#1572](https://github.com/juspay/connector-service/pull/1572)) ([`83944da`](https://github.com/juspay/connector-service/commit/83944dab7187447700b626ea748e00e5f48c4224))

### Miscellaneous Tasks

- Add logger for integrity check when it passes ([#1581](https://github.com/juspay/connector-service/pull/1581)) ([`02e639f`](https://github.com/juspay/connector-service/commit/02e639f8c03a383ba8540286eff67c36d1bc192e))

**Full Changelog:** [`2026.06.19.0...2026.06.23.0`](https://github.com/juspay/connector-service/compare/2026.06.19.0...2026.06.23.0)

- - -

## 2026.06.19.0

### Features

- **connector:** Add tsys_transit XML connector with VoidPostRefund flow ([#1508](https://github.com/juspay/connector-service/pull/1508)) ([`caa52b3`](https://github.com/juspay/connector-service/commit/caa52b3cede74b1eb8831f52dc7953ce5856a58e))
- **medusa:** Mollie Components in-page checkout with 3DS ([#1578](https://github.com/juspay/connector-service/pull/1578)) ([`9f54f19`](https://github.com/juspay/connector-service/commit/9f54f195f5d9418fe78cf0b56c4218e8e3ef626c))

### Bug Fixes

- **connector:** [Adyen] captureDelayHours + applicationInfo + metadata parity ([#16707](https://github.com/juspay/connector-service/pull/16707)) ([#1537](https://github.com/juspay/connector-service/pull/1537)) ([`f53043e`](https://github.com/juspay/connector-service/commit/f53043edac6b61a3b2574b91fd5624527ffec893))

### Miscellaneous Tasks

- **docker:** Add curl to probe outbound connector reachability ([#1576](https://github.com/juspay/connector-service/pull/1576)) ([`5dbf089`](https://github.com/juspay/connector-service/commit/5dbf089e74cc27ea2a41e5cd2a61be76889e0a1d))

**Full Changelog:** [`2026.06.18.1...2026.06.19.0`](https://github.com/juspay/connector-service/compare/2026.06.18.1...2026.06.19.0)

- - -

## 2026.06.18.1

### Features

- **connector:** Add Hyperswitch connector (PSync, RepeatPayment + incoming webhooks) ([#1507](https://github.com/juspay/connector-service/pull/1507)) ([`e3b943e`](https://github.com/juspay/connector-service/commit/e3b943e1aed4ea7c65084d2207a888c1a54531ef))
- **proto:** Add domain_data with unified airline data to authorize flows ([#1519](https://github.com/juspay/connector-service/pull/1519)) ([`47558b9`](https://github.com/juspay/connector-service/commit/47558b995faa5996de591e83ba676de922abb5ba))

### Bug Fixes

- **framework:** Added split payment and Split Refund Support ([#1565](https://github.com/juspay/connector-service/pull/1565)) ([`f3d040c`](https://github.com/juspay/connector-service/commit/f3d040c56e1ee16a4173c9bd67c4def3e375c7f5))

### Miscellaneous Tasks

- Update hyperswitch version ([#1577](https://github.com/juspay/connector-service/pull/1577)) ([`9899332`](https://github.com/juspay/connector-service/commit/9899332924ba87bf777a55231d5cc4242c4a92d0))

**Full Changelog:** [`2026.06.18.0...2026.06.18.1`](https://github.com/juspay/connector-service/compare/2026.06.18.0...2026.06.18.1)

- - -

## 2026.06.18.0

### Features

- **proto:** Add API contract for FRM service ([#1520](https://github.com/juspay/connector-service/pull/1520)) ([`053e305`](https://github.com/juspay/connector-service/commit/053e3053561a76ed9cade34529faecbf6b5b7faa))

### Bug Fixes

- **connector:** [checkout] populate network_txn_link_id from payments response ([#1509](https://github.com/juspay/connector-service/pull/1509)) ([`4d81b80`](https://github.com/juspay/connector-service/commit/4d81b8063531f6d1058f7c2eec6a6a719f047fc5))

### Miscellaneous Tasks

- Update sdk license ([#1562](https://github.com/juspay/connector-service/pull/1562)) ([`552285e`](https://github.com/juspay/connector-service/commit/552285e18c804d690018d7ff3fbf2686056e8a1a))

**Full Changelog:** [`2026.06.17.0...2026.06.18.0`](https://github.com/juspay/connector-service/compare/2026.06.17.0...2026.06.18.0)

- - -

## 2026.06.17.0

### Features

- **frm:** Scaffold empty files for new FRM service ([#1515](https://github.com/juspay/connector-service/pull/1515)) ([`b8780ec`](https://github.com/juspay/connector-service/commit/b8780ec0561cc9e00032b4401c4911b0c6111652))

### Bug Fixes

- **ci:** Harden SDK release workflows (tag-gated publish, version, deadlock, idempotent tags) ([#1536](https://github.com/juspay/connector-service/pull/1536)) ([`5a51cf8`](https://github.com/juspay/connector-service/commit/5a51cf8999216875d5edbc9629c9a1c1e34e065c))
- **connector:** Fixed Paypal authorize request diff ([#1525](https://github.com/juspay/connector-service/pull/1525)) ([`4874968`](https://github.com/juspay/connector-service/commit/4874968adfcc573087e2edad3f2d4433eda80c66))
- Medusa plugin multi session ([#1542](https://github.com/juspay/connector-service/pull/1542)) ([`2c82442`](https://github.com/juspay/connector-service/commit/2c82442248ef1893ca694fd60f62653458adafc8))

### Miscellaneous Tasks

- Fix medusa release pipeline ([#1516](https://github.com/juspay/connector-service/pull/1516)) ([`714e7d9`](https://github.com/juspay/connector-service/commit/714e7d9c47ff29577d9cf1588bc90e5abf949fb2))
- Update medusa package ([#1523](https://github.com/juspay/connector-service/pull/1523)) ([`fa602d3`](https://github.com/juspay/connector-service/commit/fa602d3eca4b966d4290cd683d158533add0b996))
- Update medusa readme ([#1531](https://github.com/juspay/connector-service/pull/1531)) ([`f94daa4`](https://github.com/juspay/connector-service/commit/f94daa4cc7983132b0501813513e5da1e0851946))
- Bump medusa version ([#1532](https://github.com/juspay/connector-service/pull/1532)) ([`8d83844`](https://github.com/juspay/connector-service/commit/8d8384402ae1257f3cb43463047fbe27333a991b))
- Update package ([#1534](https://github.com/juspay/connector-service/pull/1534)) ([`562c1db`](https://github.com/juspay/connector-service/commit/562c1db02aa2e99f0b785b508349199c3f7e2f79))

**Full Changelog:** [`2026.06.16.0...2026.06.17.0`](https://github.com/juspay/connector-service/compare/2026.06.16.0...2026.06.17.0)

- - -

## 2026.06.16.0

### Features

- **metrics:** Add feature-flagged OTLP metrics push for the gRPC server ([#1500](https://github.com/juspay/connector-service/pull/1500)) ([`190bf15`](https://github.com/juspay/connector-service/commit/190bf154d1e8271dd504e8dffee4ec300782cd18))

### Bug Fixes

- **connector:** [Qwikcilver] send bill_amount in redeem request ([#1512](https://github.com/juspay/connector-service/pull/1512)) ([`cd7bf23`](https://github.com/juspay/connector-service/commit/cd7bf23e268b8ab4f7b324e3c6f9c7c1348be650))

### Miscellaneous Tasks

- Configure plugin ([#1513](https://github.com/juspay/connector-service/pull/1513)) ([`2f4db93`](https://github.com/juspay/connector-service/commit/2f4db93dad018940d6e3d52d1429592293b74d7d))

**Full Changelog:** [`2026.06.15.0...2026.06.16.0`](https://github.com/juspay/connector-service/compare/2026.06.15.0...2026.06.16.0)

- - -

## 2026.06.15.0

### Features

- **composite:** Add verify redirect response flow ([#1498](https://github.com/juspay/connector-service/pull/1498)) ([`1ce96f1`](https://github.com/juspay/connector-service/commit/1ce96f15870a13f7d5d50163758bc30b3eebfe0f))
- **framework:** Moved eligibility flow in payout service ([#1506](https://github.com/juspay/connector-service/pull/1506)) ([`10c4a9a`](https://github.com/juspay/connector-service/commit/10c4a9ab64d81a913999f2e5ff60d3199e4d6704))

**Full Changelog:** [`2026.06.12.2...2026.06.15.0`](https://github.com/juspay/connector-service/compare/2026.06.12.2...2026.06.15.0)

- - -

## 2026.06.12.2

### Features

- **connector:** [Fiservcommercehub] [CARDS] Setup mandate & manual capture ([#1144](https://github.com/juspay/connector-service/pull/1144)) ([`445100a`](https://github.com/juspay/connector-service/commit/445100a12006e00b9333230158af99b74d0d2794))

**Full Changelog:** [`2026.06.12.1...2026.06.12.2`](https://github.com/juspay/connector-service/compare/2026.06.12.1...2026.06.12.2)

- - -

## 2026.06.12.1

### Features

- **connector:** Add payout flows for worldpay wpg and cybersource ([#1357](https://github.com/juspay/connector-service/pull/1357)) ([`821234b`](https://github.com/juspay/connector-service/commit/821234b158ca4746aa67ad90e874842136f62ccd))

### Bug Fixes

- **finix:** Capture RouterData diffs vs hyperswitch (shadow validation) ([#1499](https://github.com/juspay/connector-service/pull/1499)) ([`4cf2bce`](https://github.com/juspay/connector-service/commit/4cf2bce1e8ec414ad3ed46d011d9530bbdffd5f1))

**Full Changelog:** [`2026.06.12.0...2026.06.12.1`](https://github.com/juspay/connector-service/compare/2026.06.12.0...2026.06.12.1)

- - -

## 2026.06.12.0

### Bug Fixes

- **connector:** Fix qwikcilver superposition url patch ([#1504](https://github.com/juspay/connector-service/pull/1504)) ([`10815eb`](https://github.com/juspay/connector-service/commit/10815eb4cc8633d442d70133c285ca182135801e))

**Full Changelog:** [`2026.06.11.1...2026.06.12.0`](https://github.com/juspay/connector-service/compare/2026.06.11.1...2026.06.12.0)

- - -

## 2026.06.11.1

### Features

- **connector:** Adds new connector Qwikcilver(PineLabs) ([#1474](https://github.com/juspay/connector-service/pull/1474)) ([`6ff0923`](https://github.com/juspay/connector-service/commit/6ff0923542b413744c509bf9afb42244540e54e7))
- **coverage-report:** Add test-pass coverage mode from grpc CI reports ([#1489](https://github.com/juspay/connector-service/pull/1489)) ([`549ae03`](https://github.com/juspay/connector-service/commit/549ae03585208b5ffa8ba139069c08e79a2fd98b))
- **framework:** Introduced merchant authentication flow data ([#1460](https://github.com/juspay/connector-service/pull/1460)) ([`919cecc`](https://github.com/juspay/connector-service/commit/919cecc41937ac358f99a8a6ca1b7e6bf7effd2c))
- **ucs:** Expose capture order tax amount ([#1490](https://github.com/juspay/connector-service/pull/1490)) ([`640fba7`](https://github.com/juspay/connector-service/commit/640fba7ef58ccd320f5b72c050ca4795b353a3e3))

### Bug Fixes

- **connector:** Shadow-validation parity batch (nmi, finix, cybersource) ([#1479](https://github.com/juspay/connector-service/pull/1479)) ([`d2a6057`](https://github.com/juspay/connector-service/commit/d2a6057af3c45a40f4b19b7c9188f02f809905c3))

**Full Changelog:** [`2026.06.11.0...2026.06.11.1`](https://github.com/juspay/connector-service/compare/2026.06.11.0...2026.06.11.1)

- - -

## 2026.06.11.0

### Features

- **payconex:** Map MOTO payment_type from payment_channel ([#1496](https://github.com/juspay/connector-service/pull/1496)) ([`e713a25`](https://github.com/juspay/connector-service/commit/e713a2529cf954602271204b2b8da3c6e7ebb8f6))

### Bug Fixes

- **connector:**
  - Map NMI refund connector_refund_id to orderid for Execute and RSync ([#1497](https://github.com/juspay/connector-service/pull/1497)) ([`107c1be`](https://github.com/juspay/connector-service/commit/107c1bef444e16ad83d554d634f75dc3d2d5fc08))
  - Fixed cybersource post authenticate router data diff ([#1495](https://github.com/juspay/connector-service/pull/1495)) ([`9b93f6a`](https://github.com/juspay/connector-service/commit/9b93f6aee3f5355d02cd25ce2f1c9d2415a0bf55))
- **nexixpay:** Pre_authenticate RouterData & request diffs vs hyperswitch (shadow validation) ([#1491](https://github.com/juspay/connector-service/pull/1491)) ([`dbcab7c`](https://github.com/juspay/connector-service/commit/dbcab7c417b691b58764dba2201776b8aa83969f))
- Invoke get_webhook_api_response in webhook flow ([#1485](https://github.com/juspay/connector-service/pull/1485)) ([`ac89562`](https://github.com/juspay/connector-service/commit/ac895627a20c838c134e41facbdd5e68a14a2d4e))

**Full Changelog:** [`2026.06.10.0...2026.06.11.0`](https://github.com/juspay/connector-service/compare/2026.06.10.0...2026.06.11.0)

- - -

## 2026.06.10.0

### Features

- **core:** Add create, get and recharge core support for payment method service ([#1482](https://github.com/juspay/connector-service/pull/1482)) ([`e1ed5bd`](https://github.com/juspay/connector-service/commit/e1ed5bdfdeb3381e4d3ae31abaa3a808fd3e6a94))
- **dlocal:** GCash Recurring (CIT/MIT) end-to-end + GCash & APM redirect payment methods ([#1459](https://github.com/juspay/connector-service/pull/1459)) ([`9764a8f`](https://github.com/juspay/connector-service/commit/9764a8f0f586fc4bbac83b0fa3b964a81bdbfa6e))
- **grace:** Grace-workspace + docker host-cache CLI extraction ([#1427](https://github.com/juspay/connector-service/pull/1427)) ([`39f1010`](https://github.com/juspay/connector-service/commit/39f1010892339024a389603c754061b267a5ec53))
- **proto:** Add create, get and recharge payment method service ([#1478](https://github.com/juspay/connector-service/pull/1478)) ([`fe38bd8`](https://github.com/juspay/connector-service/commit/fe38bd853ed519ee1316f5cdb93d1e0f2973ec2a))
- **skill:** Coverage-report — meeting-ready connector coverage metrics ([#1484](https://github.com/juspay/connector-service/pull/1484)) ([`9ec9667`](https://github.com/juspay/connector-service/commit/9ec96674c7591949eba330cfb2a7951acde85b2e))
- Add South African bank names to BankNames enum ([#1443](https://github.com/juspay/connector-service/pull/1443)) ([`faafd00`](https://github.com/juspay/connector-service/commit/faafd0054dc0591a2e3a8483b19de353cd87d0b4))

### Bug Fixes

- **config:** Accept legacy mitm_ca_cert and bypass_proxy_urls as serde aliases ([#1488](https://github.com/juspay/connector-service/pull/1488)) ([`3d34f5d`](https://github.com/juspay/connector-service/commit/3d34f5d9098572dd145a3362dcae1bfc55007cc6))

**Full Changelog:** [`2026.06.09.0...2026.06.10.0`](https://github.com/juspay/connector-service/compare/2026.06.09.0...2026.06.10.0)

- - -

## 2026.06.09.0

### Bug Fixes

- **payload:** Switch from form-urlencoded to JSON serialization for all flows ([#1434](https://github.com/juspay/connector-service/pull/1434)) ([`a4b99e1`](https://github.com/juspay/connector-service/commit/a4b99e167bb248c97c47501455f7a2ca77717844))

**Full Changelog:** [`2026.06.08.1...2026.06.09.0`](https://github.com/juspay/connector-service/compare/2026.06.08.1...2026.06.09.0)

- - -

## 2026.06.08.1

### Features

- **adyen:** Populate network_txn_link_id and pmt for psync ([#1469](https://github.com/juspay/connector-service/pull/1469)) ([`6b6dc14`](https://github.com/juspay/connector-service/commit/6b6dc1420e1681e950d02e27ee5484c3eabbbd5c))
- **config:** Named proxy map + x-proxy-name header for caller-driven proxy selection ([#1238](https://github.com/juspay/connector-service/pull/1238)) ([`489dc44`](https://github.com/juspay/connector-service/commit/489dc44c2beee838ff3d6ec9807dfebad5961fa9))
- **connector:** Add PayConex (QSAPI/TSAPI) no-3DS card payments ([#1457](https://github.com/juspay/connector-service/pull/1457)) ([`2c94047`](https://github.com/juspay/connector-service/commit/2c9404756161091615c2858f9950b4b91a06bc07))

**Full Changelog:** [`2026.06.08.0...2026.06.08.1`](https://github.com/juspay/connector-service/compare/2026.06.08.0...2026.06.08.1)

- - -

## 2026.06.08.0

### Features

- **error:** Add status field to connector error details and map PACO refund errors ([#1410](https://github.com/juspay/connector-service/pull/1410)) ([`fb51089`](https://github.com/juspay/connector-service/commit/fb510897c809ca2e82961329811af16d5c5d1105))

### Bug Fixes

- **connector:**
  - Make shipping_cost optional in paypal authorize ([#1464](https://github.com/juspay/connector-service/pull/1464)) ([`410a508`](https://github.com/juspay/connector-service/commit/410a508126e778a6fd4f4c92d4a3115b3baa62e6))
  - Map NMI connector_response_reference_id to orderid for setup_mandate and repeat ([#1470](https://github.com/juspay/connector-service/pull/1470)) ([`9c34b2f`](https://github.com/juspay/connector-service/commit/9c34b2f8c9292df369f4ab93d5ccaf808fc66795))
  - Fixed request and router data diff for finix ([#1463](https://github.com/juspay/connector-service/pull/1463)) ([`c597863`](https://github.com/juspay/connector-service/commit/c597863531cbe0b45012e46d7abf5535fccf0fe0))
  - [Cybersource] use peek() for card number in card type fallback ([#1437](https://github.com/juspay/connector-service/pull/1437)) ([`92ab79e`](https://github.com/juspay/connector-service/commit/92ab79ea255e61b540c26d8165a221771ef8526a))
  - Populate finix repeat_payment mandate_reference and connector_response ([#1472](https://github.com/juspay/connector-service/pull/1472)) ([`7b7b878`](https://github.com/juspay/connector-service/commit/7b7b878c1a715e21b71237fbda22b5343420dca4))
  - SetupMandate diff fix for payload and nmi ([#1477](https://github.com/juspay/connector-service/pull/1477)) ([`65121b9`](https://github.com/juspay/connector-service/commit/65121b9291ffb9819c36048ada11dbcc4b649981))
- **nmi:** Send billing address + merchant_defined_field on repeat payment ([#1467](https://github.com/juspay/connector-service/pull/1467)) ([`2dd3045`](https://github.com/juspay/connector-service/commit/2dd30454de1561763c2d8c204b413794616c00b6))
- **setup_mandate:** Use direct amount_captured in generate_setup_mandate_response ([#1405](https://github.com/juspay/connector-service/pull/1405)) ([`2853535`](https://github.com/juspay/connector-service/commit/28535355f0536d8bff945626c6030dfc163565f6))

**Full Changelog:** [`2026.06.05.0...2026.06.08.0`](https://github.com/juspay/connector-service/compare/2026.06.05.0...2026.06.08.0)

- - -

## 2026.06.05.0

### Features

- **connector:**
  - Implement ServerSessionAuthenticationToken for razorpay ([#1450](https://github.com/juspay/connector-service/pull/1450)) ([`9a7b687`](https://github.com/juspay/connector-service/commit/9a7b687b13d93937db657517885d6494f3df2247))
  - Implement ServerSessionAuthenticationToken for payu ([#1448](https://github.com/juspay/connector-service/pull/1448)) ([`5ea0fa9`](https://github.com/juspay/connector-service/commit/5ea0fa9cf97ad8ea0088a7dc5f902450fe362287))
  - Implement ServerSessionAuthenticationToken for authorizedotnet ([#1447](https://github.com/juspay/connector-service/pull/1447)) ([`7a7aed2`](https://github.com/juspay/connector-service/commit/7a7aed2f93051462df7a1f0da0e68ff0c5df9175))
  - Add tamara connector ([#1389](https://github.com/juspay/connector-service/pull/1389)) ([`1a6f8ab`](https://github.com/juspay/connector-service/commit/1a6f8ab4563f50e4ac291f09e850fe90120a62d0))
  - Applepay integration for Bankofamerica ([#1431](https://github.com/juspay/connector-service/pull/1431)) ([`c093d17`](https://github.com/juspay/connector-service/commit/c093d17bf4b53d14ba3b39d219d3ad77d40be247))

### Testing

- **noon,worldpay,payu,peachpayments:** Harden integration test overrides ([#1429](https://github.com/juspay/connector-service/pull/1429)) ([`75aae3a`](https://github.com/juspay/connector-service/commit/75aae3a0d1fc82d70f2b736cb8a6ffdee034114c))

**Full Changelog:** [`2026.06.04.0...2026.06.05.0`](https://github.com/juspay/connector-service/compare/2026.06.04.0...2026.06.05.0)

- - -

## 2026.06.04.0

### Testing

- **redsys:** Harden integration test overrides ([#1308](https://github.com/juspay/connector-service/pull/1308)) ([`a86d319`](https://github.com/juspay/connector-service/commit/a86d3197f328ad6cae4e6bb9223e11c1c46b0a68))

**Full Changelog:** [`2026.06.03.0...2026.06.04.0`](https://github.com/juspay/connector-service/compare/2026.06.03.0...2026.06.04.0)

- - -

## 2026.06.03.0

### Features

- **connector:**
  - Juspay (EC API) with 6 core flows + multi-PM Authorize ([#1366](https://github.com/juspay/connector-service/pull/1366)) ([`09b03bc`](https://github.com/juspay/connector-service/commit/09b03bce14c11cf94bcbbe5948e40aea1c99afd0))
  - Nexixpay SetupRecurring + RepeatPayment (MIT) ([#1401](https://github.com/juspay/connector-service/pull/1401)) ([`b3c86a5`](https://github.com/juspay/connector-service/commit/b3c86a59a531244e4f24a6a4dda6f1ccc5028edb))
- **globalgetnet:** Boleto + Pix QR + full UCS 3DS + Cofre PaymentMethodToken (LATAM) ([#1373](https://github.com/juspay/connector-service/pull/1373)) ([`96eb340`](https://github.com/juspay/connector-service/commit/96eb3409a153aabd7f4b43ce2907dccfa5b84d1a))
- **wallets:** Consolidate successful Adyen (WeChatPay, MobilePay, MbWay) & Stripe (Alma) wallet/paylater PMs ([#1418](https://github.com/juspay/connector-service/pull/1418)) ([`25fe886`](https://github.com/juspay/connector-service/commit/25fe8864af49f568c00ae5ea340fdd6941c092de))

### Documentation

- Add payout engineering blog — Hyperswitch Prism ([#1246](https://github.com/juspay/connector-service/pull/1246)) ([`5269996`](https://github.com/juspay/connector-service/commit/52699962a0ccd5b83e162bd97e1e010b02a7e4db))

**Full Changelog:** [`2026.06.02.0...2026.06.03.0`](https://github.com/juspay/connector-service/compare/2026.06.02.0...2026.06.03.0)

- - -

## 2026.06.02.0

### Features

- **adyen:** Support AliPayHk wallet ([#1423](https://github.com/juspay/connector-service/pull/1423)) ([`ed0f79c`](https://github.com/juspay/connector-service/commit/ed0f79c1515ca11ab8e9993adfd97351f319c2d8))
- **composite_service:** Add server session authentication token in composite authorize flow ([#1426](https://github.com/juspay/connector-service/pull/1426)) ([`b7d8ead`](https://github.com/juspay/connector-service/commit/b7d8ead9d546a2e62392d9190b9662421ad72a77))
- **framework:** Fixed the Connector Variant Type for Payout and Payin ([#1425](https://github.com/juspay/connector-service/pull/1425)) ([`f5195e3`](https://github.com/juspay/connector-service/commit/f5195e3ee60e39003e11d5ab67a146c7b7896d28))

**Full Changelog:** [`2026.06.01.0...2026.06.02.0`](https://github.com/juspay/connector-service/compare/2026.06.01.0...2026.06.02.0)

- - -

## 2026.06.01.0

### Bug Fixes

- **connector:** Update types.rs for payouts ([#1430](https://github.com/juspay/connector-service/pull/1430)) ([`2fd7868`](https://github.com/juspay/connector-service/commit/2fd78686639fe4c3820e47f8955c0be2a8ab95cd))

**Full Changelog:** [`2026.05.28.0...2026.06.01.0`](https://github.com/juspay/connector-service/compare/2026.05.28.0...2026.06.01.0)

- - -

## 2026.05.28.0

### Features

- **connector:**
  - Implement CreateConnectorCustomer for payload ([#1391](https://github.com/juspay/connector-service/pull/1391)) ([`4d97105`](https://github.com/juspay/connector-service/commit/4d971059ad3993a46d9b65720359a202e03ae35f))
  - Implement Pay.SetupRecurring for fiuu ([#1399](https://github.com/juspay/connector-service/pull/1399)) ([`fad20a6`](https://github.com/juspay/connector-service/commit/fad20a6da1237b5c426634c2097881876ca7036a))
  - Implement Pay.SetupRecurring for braintree ([#1397](https://github.com/juspay/connector-service/pull/1397)) ([`6687a25`](https://github.com/juspay/connector-service/commit/6687a258646dd8e28b7ed8d41234daadde721fa7))
  - Webhook integrity check ENUM support added in ucs ([#1378](https://github.com/juspay/connector-service/pull/1378)) ([`a5830ce`](https://github.com/juspay/connector-service/commit/a5830ceec509a5183b90941d51cdd463c6be06f3))
- [InterPayments] implement surcharge payment & refund event handling via notify connector ([#1369](https://github.com/juspay/connector-service/pull/1369)) ([`166697d`](https://github.com/juspay/connector-service/commit/166697dc9ae7c32eaad017c12b3172a510a73604))

### Documentation

- Add PayoutService API reference documentation ([#1340](https://github.com/juspay/connector-service/pull/1340)) ([`29554ed`](https://github.com/juspay/connector-service/commit/29554ed7046ca481c927dc64bdc4c3b8ad7dcff3))

**Full Changelog:** [`2026.05.26.1...2026.05.28.0`](https://github.com/juspay/connector-service/compare/2026.05.26.1...2026.05.28.0)

- - -

## 2026.05.26.1

### Features

- **framework:** Refactor Payout flows in domain and integration layer ([#1388](https://github.com/juspay/connector-service/pull/1388)) ([`d6cf55b`](https://github.com/juspay/connector-service/commit/d6cf55b58cea5f7abdd150e3cae21343afc4fbca))

### Bug Fixes

- **connector:** 2c2p_paco fix superposition url ([#1411](https://github.com/juspay/connector-service/pull/1411)) ([`17e7fe8`](https://github.com/juspay/connector-service/commit/17e7fe8e21a0209d99d3b04dcd1ec785af810f45))

### Miscellaneous Tasks

- Change Sanlam connector name to AbsaSanlam ([#1390](https://github.com/juspay/connector-service/pull/1390)) ([`f26f7bd`](https://github.com/juspay/connector-service/commit/f26f7bd00ce127aaeec7c2d87d63fcca65b151a8))

**Full Changelog:** [`2026.05.26.0...2026.05.26.1`](https://github.com/juspay/connector-service/compare/2026.05.26.0...2026.05.26.1)

- - -

## 2026.05.26.0

### Features

- **connector:** Implement Reverse (VoidPostCapture) for PlaceToPay ([#1288](https://github.com/juspay/connector-service/pull/1288)) ([`d84328d`](https://github.com/juspay/connector-service/commit/d84328da3eb61cebbc0e57654a8465386018f08f))

**Full Changelog:** [`2026.05.25.0...2026.05.26.0`](https://github.com/juspay/connector-service/compare/2026.05.25.0...2026.05.26.0)

- - -

## 2026.05.25.0

### Bug Fixes

- Populate proto-backed fields in proto-to-domain mappings ([#1231](https://github.com/juspay/connector-service/pull/1231)) ([`1a1fe66`](https://github.com/juspay/connector-service/commit/1a1fe6649974bb7caaa75ca9118b64d834ca00bb))

### Testing

- **bambora:** Harden integration test overrides ([#1317](https://github.com/juspay/connector-service/pull/1317)) ([`57e8e7e`](https://github.com/juspay/connector-service/commit/57e8e7ea8150df273dc8696b39556aea6276e979))
- **datatrans:** Harden integration test overrides ([#1286](https://github.com/juspay/connector-service/pull/1286)) ([`dbfd68b`](https://github.com/juspay/connector-service/commit/dbfd68be6d981fbb5c7f7cee4a9e6a45ab6a23df))
- **multisafepay:** Harden integration test overrides ([#1296](https://github.com/juspay/connector-service/pull/1296)) ([`380acf9`](https://github.com/juspay/connector-service/commit/380acf95c00469ccd184eec57d4f352a7c0f0ce9))
- **powertranz:** Harden integration test overrides ([#1305](https://github.com/juspay/connector-service/pull/1305)) ([`5a55147`](https://github.com/juspay/connector-service/commit/5a55147877059d3c9a735586bbdbeef0896e3995))
- **shift4:** Harden integration test overrides ([#1311](https://github.com/juspay/connector-service/pull/1311)) ([`f2ddb22`](https://github.com/juspay/connector-service/commit/f2ddb227d1819c861db79b45f5321395a67c8cba))
- **wellsfargo:** Harden integration test overrides ([#1314](https://github.com/juspay/connector-service/pull/1314)) ([`b796f22`](https://github.com/juspay/connector-service/commit/b796f229822f1f36d1bf77a789beced423206211))

**Full Changelog:** [`2026.05.22.0...2026.05.25.0`](https://github.com/juspay/connector-service/compare/2026.05.22.0...2026.05.25.0)

- - -

## 2026.05.22.0

### Features

- **connector:**
  - Implement Reverse (VoidPostCapture) for bankofamerica ([#1283](https://github.com/juspay/connector-service/pull/1283)) ([`95e1229`](https://github.com/juspay/connector-service/commit/95e1229e1975fb0ac82c4ba9ad499a7dd03d04e0))
  - Implement Reverse (VoidPostCapture) for authorizedotnet ([#1276](https://github.com/juspay/connector-service/pull/1276)) ([`1fb0984`](https://github.com/juspay/connector-service/commit/1fb09840ca49a28a63ef91174abaa23d3e10dc5e))
  - Implement Reverse (VoidPostCapture) for WorldpayXML ([#1285](https://github.com/juspay/connector-service/pull/1285)) ([`98c5838`](https://github.com/juspay/connector-service/commit/98c58388c6e1d87ea73dd9d0b2a5cef5ee2da3a1))
- **twoc_twop_paco:** Add connector_order_id for refund ([#1377](https://github.com/juspay/connector-service/pull/1377)) ([`648f5f7`](https://github.com/juspay/connector-service/commit/648f5f7f4ecd8be6ba96c934dc920808e1ca3afa))
- Add surcharge flow ([#1279](https://github.com/juspay/connector-service/pull/1279)) ([`75dff40`](https://github.com/juspay/connector-service/commit/75dff403a399421992032e2a27329eb240d422bb))

### Bug Fixes

- **codegen:** Add missing _connector_config param to add_connector.sh template ([#1384](https://github.com/juspay/connector-service/pull/1384)) ([`0a61ff6`](https://github.com/juspay/connector-service/commit/0a61ff6dbbc3b1330cff7c06e684745736db59f7))

### Testing

- **paypal:** Harden integration test overrides ([#1302](https://github.com/juspay/connector-service/pull/1302)) ([`cca6a9d`](https://github.com/juspay/connector-service/commit/cca6a9dc1da8b2470f571dbb95b5a779bc71a0f8))

**Full Changelog:** [`2026.05.21.0...2026.05.22.0`](https://github.com/juspay/connector-service/compare/2026.05.21.0...2026.05.22.0)

- - -

## 2026.05.21.0

### Bug Fixes

- **connector:**
  - [Trustly] Make customer related fields optional in webhooks ([#1371](https://github.com/juspay/connector-service/pull/1371)) ([`32b8d82`](https://github.com/juspay/connector-service/commit/32b8d82253644fed16739113b6e70d508a05a111))
  - [Truelayer] Pass reference field in payments request ([#1375](https://github.com/juspay/connector-service/pull/1375)) ([`88e6b6a`](https://github.com/juspay/connector-service/commit/88e6b6a1d57c710d18e61cb7a39a7b05181e323f))

### Refactors

- **connector:** Connector config auth added for ACI ([#1139](https://github.com/juspay/connector-service/pull/1139)) ([`e49dc14`](https://github.com/juspay/connector-service/commit/e49dc1449ffcee89da26aec820a6b426631c8209))

**Full Changelog:** [`2026.05.20.0...2026.05.21.0`](https://github.com/juspay/connector-service/compare/2026.05.20.0...2026.05.21.0)

- - -

## 2026.05.20.0

### Features

- **connector:** Support for paypal payouts ([#1203](https://github.com/juspay/connector-service/pull/1203)) ([`0261398`](https://github.com/juspay/connector-service/commit/0261398884cd8cf8fdc5a2544e89c86268f7a580))

**Full Changelog:** [`2026.05.19.1...2026.05.20.0`](https://github.com/juspay/connector-service/compare/2026.05.19.1...2026.05.20.0)

- - -

## 2026.05.19.1

### Features

- **connector:**
  - Implement Reverse (VoidPostCapture) for fiservemea ([#1301](https://github.com/juspay/connector-service/pull/1301)) ([`bdb37e0`](https://github.com/juspay/connector-service/commit/bdb37e04f56154acedae77cd4c0ce051e6fa5a2a))
  - Implement Reverse (VoidPostCapture) for adyen ([#1277](https://github.com/juspay/connector-service/pull/1277)) ([`4656d5c`](https://github.com/juspay/connector-service/commit/4656d5c22c0ceada5004a8cb366e0577330961f8))
  - Implement Reverse (VoidPostCapture) for cybersource ([#1278](https://github.com/juspay/connector-service/pull/1278)) ([`0d48651`](https://github.com/juspay/connector-service/commit/0d48651caca2d64514fc31add3dcc208493e9e7f))

### Refactors

- **proto:** Group wallet payment methods by flow type ([#1356](https://github.com/juspay/connector-service/pull/1356)) ([`df6b261`](https://github.com/juspay/connector-service/commit/df6b2611c8227a2e43f2d8c0c2b9f99c0c567151))

### Testing

- **nuvei:** Harden integration test overrides ([#1299](https://github.com/juspay/connector-service/pull/1299)) ([`3286746`](https://github.com/juspay/connector-service/commit/32867461eaabdbfa58810404d00c7c064eb9ec7c))

**Full Changelog:** [`2026.05.19.0...2026.05.19.1`](https://github.com/juspay/connector-service/compare/2026.05.19.0...2026.05.19.1)

- - -

## 2026.05.19.0

### Features

- **connector:**
  - Implement Reverse (VoidPostCapture) for jpmorgan ([#1281](https://github.com/juspay/connector-service/pull/1281)) ([`c33f182`](https://github.com/juspay/connector-service/commit/c33f182db4c95c4bbce96b9d5caf88da46894d41))
  - Implement Reverse (VoidPostCapture) for authipay ([#1298](https://github.com/juspay/connector-service/pull/1298)) ([`af473c4`](https://github.com/juspay/connector-service/commit/af473c4c8758ae6a07d88b6a0d8f83f8c44cb71b))

### Bug Fixes

- **connector:** [Truelayer] Populate sender_payment_instrument_id from psync response ([#1362](https://github.com/juspay/connector-service/pull/1362)) ([`79cfb69`](https://github.com/juspay/connector-service/commit/79cfb69eaa559081f9ded1dc98ce5201bd0e874d))

**Full Changelog:** [`2026.05.18.1...2026.05.19.0`](https://github.com/juspay/connector-service/compare/2026.05.18.1...2026.05.19.0)

- - -

## 2026.05.18.1

### Features

- **shadow:** Add x-merchant-id header to outgoing shadow mode requests ([#1310](https://github.com/juspay/connector-service/pull/1310)) ([`cce18ed`](https://github.com/juspay/connector-service/commit/cce18ed0742a90f3312861139d74933b247d0403))

### Bug Fixes

- **airwallex:** Fix parity for psync and createorder 5 field-mapping divergences ([#1213](https://github.com/juspay/connector-service/pull/1213)) ([`4cadc99`](https://github.com/juspay/connector-service/commit/4cadc99e96185c6b6f3c5c92bbdb756d1b1d3e9a))
- **connector:** [twoc_twop_paco] rename creq to raw_creq and add raw_connector_response ([#1355](https://github.com/juspay/connector-service/pull/1355)) ([`a40bcec`](https://github.com/juspay/connector-service/commit/a40bceccd6b7a707a5385cfb27b78062a350662c))
- Added Euler-UCS mass enabled gateways in params patch ([#1316](https://github.com/juspay/connector-service/pull/1316)) ([`42b26c2`](https://github.com/juspay/connector-service/commit/42b26c29de685736a69cbbf3ee246ea164499d22))

### Testing

- **bankofamerica:** Harden integration test overrides ([#1318](https://github.com/juspay/connector-service/pull/1318)) ([`305c44c`](https://github.com/juspay/connector-service/commit/305c44c1d7bbd33ff4c1852203525f9c3b811daa))
- **billwerk:** Harden integration test overrides ([#1280](https://github.com/juspay/connector-service/pull/1280)) ([`f889be3`](https://github.com/juspay/connector-service/commit/f889be331167f1fb6a84a92e6fbea489bc87ebe0))
- **cybersource:** Harden integration test overrides ([#1284](https://github.com/juspay/connector-service/pull/1284)) ([`776d4e9`](https://github.com/juspay/connector-service/commit/776d4e9bc121871329fbc207e733a3d5a667cc31))
- **globalpay:** Harden integration test overrides ([#1290](https://github.com/juspay/connector-service/pull/1290)) ([`1864dc9`](https://github.com/juspay/connector-service/commit/1864dc9396da12f28001c915594f5716a09053cb))
- **stax:** Harden integration test overrides ([#1312](https://github.com/juspay/connector-service/pull/1312)) ([`688cb05`](https://github.com/juspay/connector-service/commit/688cb05a08eb946f7b653597613a7f681b860181))
- **trustpay:** Harden integration test overrides ([#1313](https://github.com/juspay/connector-service/pull/1313)) ([`31bf23d`](https://github.com/juspay/connector-service/commit/31bf23d25b2e4b7589a0933c09be32dd46cdd56f))
- **worldpayvantiv:** Harden integration test overrides ([#1315](https://github.com/juspay/connector-service/pull/1315)) ([`1777410`](https://github.com/juspay/connector-service/commit/1777410c74785775c10f9291a689344c484af6f9))

**Full Changelog:** [`2026.05.18.0...2026.05.18.1`](https://github.com/juspay/connector-service/compare/2026.05.18.0...2026.05.18.1)

- - -

## 2026.05.18.0

### Features

- **composite_service:** Extend CompositeAuthorize with stateless 3DS authN decider ([#1036](https://github.com/juspay/connector-service/pull/1036)) ([`4f6bbfc`](https://github.com/juspay/connector-service/commit/4f6bbfca3f70f5b2573e970a48fcd3148b1f4dea))

**Full Changelog:** [`2026.05.15.1...2026.05.18.0`](https://github.com/juspay/connector-service/compare/2026.05.15.1...2026.05.18.0)

- - -

## 2026.05.15.1

### Features

- **connector:**
  - Implement Reverse (VoidPostCapture) for datatrans ([#1293](https://github.com/juspay/connector-service/pull/1293)) ([`c16b7de`](https://github.com/juspay/connector-service/commit/c16b7de95211c6a34845f9efb10d2908663c3202))
  - Implement Reverse (VoidPostCapture) for braintree ([#1292](https://github.com/juspay/connector-service/pull/1292)) ([`d864a9f`](https://github.com/juspay/connector-service/commit/d864a9fce121b41177edd4a9076efc03653e6a17))
  - Add sender_payment_instrument_id in webhooks to support closed loop payouts ([#1350](https://github.com/juspay/connector-service/pull/1350)) ([`1a23e63`](https://github.com/juspay/connector-service/commit/1a23e638a5d273d62638bc81b35cd9e71d974cd5))

**Full Changelog:** [`2026.05.15.0...2026.05.15.1`](https://github.com/juspay/connector-service/compare/2026.05.15.0...2026.05.15.1)

- - -

## 2026.05.15.0

### Features

- **connector:** Add 2C2P PACO connector ([#1273](https://github.com/juspay/connector-service/pull/1273)) ([`f028335`](https://github.com/juspay/connector-service/commit/f02833532cfbe123a4be6b9468d8fbb6bd57846f))

### Bug Fixes

- **hardening:** Test overrides for nmi and payload connectors ([#1263](https://github.com/juspay/connector-service/pull/1263)) ([`090ef8c`](https://github.com/juspay/connector-service/commit/090ef8c5d517e3597889aa9007c43716a211cfef))

### Testing

- **mollie:** Harden integration test overrides ([#1319](https://github.com/juspay/connector-service/pull/1319)) ([`4951d88`](https://github.com/juspay/connector-service/commit/4951d8873556752ce1a3105c188d7b440bad2e87))

### Miscellaneous Tasks

- **codegen:** Migrate add_connector.sh to macro-based flow stubs ([#1345](https://github.com/juspay/connector-service/pull/1345)) ([`26fb651`](https://github.com/juspay/connector-service/commit/26fb6513c5edab970c5c139c3f42b47e1deff574))
- **grace:** Dual-path tech spec generation + self-healing recovery ([#1344](https://github.com/juspay/connector-service/pull/1344)) ([`9400ef2`](https://github.com/juspay/connector-service/commit/9400ef23f6028e46f4e4fd671a4fc80f719f9f47))

**Full Changelog:** [`2026.05.14.0...2026.05.15.0`](https://github.com/juspay/connector-service/compare/2026.05.14.0...2026.05.15.0)

- - -

## 2026.05.14.0

### Features

- **connector:**
  - [iMerchant Solutions] Add Support for Card based CIT and MIT ([#1304](https://github.com/juspay/connector-service/pull/1304)) ([`453057a`](https://github.com/juspay/connector-service/commit/453057a42d77ad213f007187b6a97f6934da4db8))
  - Add payment webhooks for Sanlam ([#1266](https://github.com/juspay/connector-service/pull/1266)) ([`b6b277d`](https://github.com/juspay/connector-service/commit/b6b277d85ed9df1dea0c9c5cc688ca216a9e5ab1))
  - Implement Reverse (VoidPostCapture) for worldpayvantiv ([#1295](https://github.com/juspay/connector-service/pull/1295)) ([`e78d3e2`](https://github.com/juspay/connector-service/commit/e78d3e23aa58f982bb6265c5b55baf326505c57f))
- **connectors:** Add messages for unsupported flows ([#1164](https://github.com/juspay/connector-service/pull/1164)) ([`71fd3cd`](https://github.com/juspay/connector-service/commit/71fd3cd45b0519af32dac82666a08fcaf76b28bd))

### Bug Fixes

- **authorizedotnet/authorize:** Map HeldForReview to Unresolved ([#1210](https://github.com/juspay/connector-service/pull/1210)) ([`1d3ab73`](https://github.com/juspay/connector-service/commit/1d3ab73a539f92518ef51c80b9728ad517c6486b))
- **connector:** Add Auth-Token-Type HMAC header for authipay authorize ([#1194](https://github.com/juspay/connector-service/pull/1194)) ([`7af9fd0`](https://github.com/juspay/connector-service/commit/7af9fd0826cadd20c9a614bc4fee2a8a15c6fc31))

**Full Changelog:** [`2026.05.12.0...2026.05.14.0`](https://github.com/juspay/connector-service/compare/2026.05.12.0...2026.05.14.0)

- - -

## 2026.05.12.0

### Bug Fixes

- **ci:** Truncate release notes to GitHub 125K release body limit ([#1275](https://github.com/juspay/connector-service/pull/1275)) ([`3e71b54`](https://github.com/juspay/connector-service/commit/3e71b54f2e8511c54017fe9d64de7a4b82c58656))

### Documentation

- Blog for money framework ([#1230](https://github.com/juspay/connector-service/pull/1230)) ([`6282bc8`](https://github.com/juspay/connector-service/commit/6282bc8e03cdcdc3324009d8997d39f5b9b0b231))

**Full Changelog:** [`2026.05.11.0...2026.05.12.0`](https://github.com/juspay/connector-service/compare/2026.05.11.0...2026.05.12.0)

- - -

## 2026.05.11.0

### Features

- **connector:** Implement BankDebit for cybersource (review fixes) ([#1190](https://github.com/juspay/connector-service/pull/1190)) ([`6b353b7`](https://github.com/juspay/connector-service/commit/6b353b777cf53dc60a7700e8fa92a92621cdeff0))
- **framework:** Webhook auth flexibility trait parser ([#1200](https://github.com/juspay/connector-service/pull/1200)) ([`79fd1b4`](https://github.com/juspay/connector-service/commit/79fd1b4adc637a9e043ea06556a04fc8712070a4))

### Bug Fixes

- **ci:** Add missing actions and id-token permissions to release workflow ([#1268](https://github.com/juspay/connector-service/pull/1268)) ([`442f9c9`](https://github.com/juspay/connector-service/commit/442f9c9846a6ada2049a0539ac67e00752cc526d))

### Documentation

- **grace:** Tighten hardening and test workflow guidance ([#1237](https://github.com/juspay/connector-service/pull/1237)) ([`85a233e`](https://github.com/juspay/connector-service/commit/85a233eff4c2f3a7c2991bfc08431afb16eac19d))

**Full Changelog:** [`2026.05.08.0...2026.05.11.0`](https://github.com/juspay/connector-service/compare/2026.05.08.0...2026.05.11.0)

- - -

## 2026.05.08.0

### Bug Fixes

- **connector:** [Trustly] Skip serializing fields if none ([#1247](https://github.com/juspay/connector-service/pull/1247)) ([`2fc84fc`](https://github.com/juspay/connector-service/commit/2fc84fc0ceca1796e8faee0fc7afea3c8cc08afe))

**Full Changelog:** [`2026.05.07.1...2026.05.08.0`](https://github.com/juspay/connector-service/compare/2026.05.07.1...2026.05.08.0)

- - -

## 2026.05.07.1

### Features

- **connector:** Add payout flows to loonio ([#1197](https://github.com/juspay/connector-service/pull/1197)) ([`bf16c14`](https://github.com/juspay/connector-service/commit/bf16c140fd90e74d892cd3bd579c4bc16621fd54))
- **proto:** Add API contract for surcharge granular flow ([#1232](https://github.com/juspay/connector-service/pull/1232)) ([`1ef8761`](https://github.com/juspay/connector-service/commit/1ef876126c42e1ed216f61845cff508a90badcf5))

### Bug Fixes

- **connector:** [Trustly] Fix country handling in the request ([#1241](https://github.com/juspay/connector-service/pull/1241)) ([`93bb564`](https://github.com/juspay/connector-service/commit/93bb564cec1f8ba972907544f90eca66f6b733da))
- **nuvei:** Fix positive override test bugs in CreateOrder status expectations ([#1208](https://github.com/juspay/connector-service/pull/1208)) ([`e5b3618`](https://github.com/juspay/connector-service/commit/e5b36180a0fb314bde8cb4e63ea23e37acf31e81))
- Fix injector flow ([#1165](https://github.com/juspay/connector-service/pull/1165)) ([`f77e758`](https://github.com/juspay/connector-service/commit/f77e7583810dae11dcfb0ad7713bdd7d3066bc09))

### Miscellaneous Tasks

- Bump SDK versions — npm 0.0.9, PyPI 0.0.5, Maven 0.0.6 ([#1244](https://github.com/juspay/connector-service/pull/1244)) ([`3060f0e`](https://github.com/juspay/connector-service/commit/3060f0e421b3034b1cdb58154a7de1f01e2cc93a))

**Full Changelog:** [`2026.05.07.0...2026.05.07.1`](https://github.com/juspay/connector-service/compare/2026.05.07.0...2026.05.07.1)

- - -

## 2026.05.07.0

### Bug Fixes

- **connector:** [Truelayer] Make phone details optional ([#1228](https://github.com/juspay/connector-service/pull/1228)) ([`9fa70a6`](https://github.com/juspay/connector-service/commit/9fa70a6f8512f69ebeeb63a7d6e70a854ed777c6))

### Miscellaneous Tasks

- Add blog about ffi ([#1209](https://github.com/juspay/connector-service/pull/1209)) ([`8bb216d`](https://github.com/juspay/connector-service/commit/8bb216d125b48d694552fe96b72d59d7b4d43b40))

**Full Changelog:** [`2026.05.06.0...2026.05.07.0`](https://github.com/juspay/connector-service/compare/2026.05.06.0...2026.05.07.0)

- - -

## 2026.05.06.0

### Features

- **connector:**
  - [iMerchant Solutions] Implement Payment and Refund Webhooks ([#1185](https://github.com/juspay/connector-service/pull/1185)) ([`aa4bc5d`](https://github.com/juspay/connector-service/commit/aa4bc5dbbe236a65734d4bd8867831302c7986b4))
  - Implement CreateClientAuthenticationToken for Revolut ([#993](https://github.com/juspay/connector-service/pull/993)) ([`86d3b5e`](https://github.com/juspay/connector-service/commit/86d3b5e13ae455ab6bc6b667d328caead700cb7d))
- **server:** Add config toggle for raw connector request/response storage ([#1199](https://github.com/juspay/connector-service/pull/1199)) ([`3da02a9`](https://github.com/juspay/connector-service/commit/3da02a9fd5d40cd7f422995a2530665431ed8af8))

**Full Changelog:** [`2026.05.05.0...2026.05.06.0`](https://github.com/juspay/connector-service/compare/2026.05.05.0...2026.05.06.0)

- - -

## 2026.05.05.0

### Features

- **grace:** Add hardening workflow for connector test suite ([#1196](https://github.com/juspay/connector-service/pull/1196)) ([`cf39d28`](https://github.com/juspay/connector-service/commit/cf39d288a5fc7aa92ceb7ebf7e1928ad8784ec01))
- **payouts:** Audit Itaubank for Production ([#1053](https://github.com/juspay/connector-service/pull/1053)) ([`d47a8d0`](https://github.com/juspay/connector-service/commit/d47a8d04d0338bba0719efec3e7cff8220df3f96))

**Full Changelog:** [`2026.05.01.0...2026.05.05.0`](https://github.com/juspay/connector-service/compare/2026.05.01.0...2026.05.05.0)

- - -

## 2026.05.01.0

### Features

- **connector:** Implement MIT for jpmorgan ([#908](https://github.com/juspay/connector-service/pull/908)) ([`d72421d`](https://github.com/juspay/connector-service/commit/d72421df1db2fba23c3bf992506b6b09e9ea587f))

**Full Changelog:** [`2026.04.30.0...2026.05.01.0`](https://github.com/juspay/connector-service/compare/2026.04.30.0...2026.05.01.0)

- - -

## 2026.04.30.0

### Features

- **connector:**
  - [nuvei] introduce bank redirect payment method ([#662](https://github.com/juspay/connector-service/pull/662)) ([`57fecb7`](https://github.com/juspay/connector-service/commit/57fecb78b3ca5e33d7a71116e4f99308b86170c0))
  - [AXIS_BANK] integrate juspay upi stack payin flows ([#1162](https://github.com/juspay/connector-service/pull/1162)) ([`2a01185`](https://github.com/juspay/connector-service/commit/2a01185bf5bfcea88f67986bf57117e455d12b42))
  - Wire easebuzz with two-step seamless flow ([#1095](https://github.com/juspay/connector-service/pull/1095)) ([`bb70908`](https://github.com/juspay/connector-service/commit/bb70908055c7fe6a5da3eab37d71b76f286fa27e))

### Bug Fixes

- **connector:** [tsys] wire SetupRecurring -> Charge MIT chain ([#1071](https://github.com/juspay/connector-service/pull/1071)) ([`af55fe6`](https://github.com/juspay/connector-service/commit/af55fe64d98745b0484165b95e50bfbe195ecf58))

### Documentation

- **grace:** Fix rulesbook gaps - add missing flows, patterns, and codegen improvements ([#861](https://github.com/juspay/connector-service/pull/861)) ([`b37cec4`](https://github.com/juspay/connector-service/commit/b37cec45b24d3b8740287573786a6025c5d90418))

**Full Changelog:** [`2026.04.29.0...2026.04.30.0`](https://github.com/juspay/connector-service/compare/2026.04.29.0...2026.04.30.0)

- - -

## 2026.04.29.0

### Features

- **connector:**
  - Implement MIT for trustpayments ([#919](https://github.com/juspay/connector-service/pull/919)) ([`f1df89f`](https://github.com/juspay/connector-service/commit/f1df89f9f148c3285acf0b9aab68ab6f75fc4cf7))
  - Implement BankDebit for nuvei (review fixes) ([#1192](https://github.com/juspay/connector-service/pull/1192)) ([`db4b679`](https://github.com/juspay/connector-service/commit/db4b67987fce94e8aa4b19c30d7ce056f44aa423))
- **core:** GRPC error responses with structured proto error details ([#1163](https://github.com/juspay/connector-service/pull/1163)) ([`e7ea66b`](https://github.com/juspay/connector-service/commit/e7ea66bab157e1a575b61ca5889b1a5771e98efa))
- **phonepe:** Implement all payment flows with UPI, wallet, and webhook support ([#1094](https://github.com/juspay/connector-service/pull/1094)) ([`0ff19ef`](https://github.com/juspay/connector-service/commit/0ff19ef7052aee20793aa943fddb8e9361605170))

### Documentation

- **readme:** Fix broken hyperlink to connector coverage ([#1189](https://github.com/juspay/connector-service/pull/1189)) ([`04113ac`](https://github.com/juspay/connector-service/commit/04113acf50309e558d813bca04fb9f49040b5ccc))

**Full Changelog:** [`2026.04.28.0...2026.04.29.0`](https://github.com/juspay/connector-service/compare/2026.04.28.0...2026.04.29.0)

- - -

## 2026.04.28.0

### Features

- **connector:**
  - Implement MIT for peachpayments ([#912](https://github.com/juspay/connector-service/pull/912)) ([`4a14e4f`](https://github.com/juspay/connector-service/commit/4a14e4fd91001d84c06aac1040f1f9649e61e627))
  - Implement MIT for paybox ([#909](https://github.com/juspay/connector-service/pull/909)) ([`b5aec2b`](https://github.com/juspay/connector-service/commit/b5aec2b55737a0ab4d3d1553682261316cf670bf))
  - Implement SetupRecurring for stax ([#1065](https://github.com/juspay/connector-service/pull/1065)) ([`c3119de`](https://github.com/juspay/connector-service/commit/c3119def15ee84cab81ff8350741cef9c43a5433))

**Full Changelog:** [`2026.04.27.1...2026.04.28.0`](https://github.com/juspay/connector-service/compare/2026.04.27.1...2026.04.28.0)

- - -

## 2026.04.27.1

### Features

- **connector:**
  - Implement MIT for barclaycard ([#900](https://github.com/juspay/connector-service/pull/900)) ([`19f2317`](https://github.com/juspay/connector-service/commit/19f2317c14ee9a63af0fb8e577f9bd32acf7b9bc))
  - Implement MIT for Rapyd ([#880](https://github.com/juspay/connector-service/pull/880)) ([`36cfbeb`](https://github.com/juspay/connector-service/commit/36cfbeb3b69566037fae565328da7b843ea5ea6e))
- **wallets:** Add more wallets in field probe ([#1182](https://github.com/juspay/connector-service/pull/1182)) ([`1019373`](https://github.com/juspay/connector-service/commit/10193731058e20c6ac054838d868398291c5543d))

### Bug Fixes

- **connector:** [globalpay] pass permissions in clientauth flow ([#1090](https://github.com/juspay/connector-service/pull/1090)) ([`bdc981d`](https://github.com/juspay/connector-service/commit/bdc981d8123632258baff4ccaac2e109f1f9a35f))
- **events:** Stringify post-transformation CKH field names ([#1183](https://github.com/juspay/connector-service/pull/1183)) ([`c57fcb5`](https://github.com/juspay/connector-service/commit/c57fcb52d83ee95a81779c1d2c3c7defb0c62086))

### Refactors

- **connector:** Ppro webhooks fix. ([#1178](https://github.com/juspay/connector-service/pull/1178)) ([`5a8e20c`](https://github.com/juspay/connector-service/commit/5a8e20c28745a6ac60e96ec011321985c7bce421))
- Rename test suite identifiers from snake_case to ServiceName/FlowName format ([#999](https://github.com/juspay/connector-service/pull/999)) ([`bd36f59`](https://github.com/juspay/connector-service/commit/bd36f596b57676d0e41986827b8610f178956565))

### Documentation

- Sync README updates and add FAQs ([#1171](https://github.com/juspay/connector-service/pull/1171)) ([`0776694`](https://github.com/juspay/connector-service/commit/07766943a934ab58ae4e0a0973f13ae4a7cb2905))

**Full Changelog:** [`2026.04.27.0...2026.04.27.1`](https://github.com/juspay/connector-service/compare/2026.04.27.0...2026.04.27.1)

- - -

## 2026.04.27.0

### Features

- **test-suite:** UPI test scenarios + sandbox-interaction harness extensions for razorpay, phonepe, cashfree, paytm ([#1161](https://github.com/juspay/connector-service/pull/1161)) ([`a0bb4bc`](https://github.com/juspay/connector-service/commit/a0bb4bc19b0d318eb13546e3bc9bf57fb08ef501))

**Full Changelog:** [`2026.04.24.1...2026.04.27.0`](https://github.com/juspay/connector-service/compare/2026.04.24.1...2026.04.27.0)

- - -

## 2026.04.24.1

### Bug Fixes

- CS_ format connector_request_kafka.brokers parsing list fix ([#1172](https://github.com/juspay/connector-service/pull/1172)) ([`8e483e6`](https://github.com/juspay/connector-service/commit/8e483e603d9bbbea706beade9de918047f168194))

### Refactors

- **connector:** Resolved amount & txnId population issue. ([#1169](https://github.com/juspay/connector-service/pull/1169)) ([`a195cdb`](https://github.com/juspay/connector-service/commit/a195cdb518a88be733c6d3edcd6013349499cb3d))

**Full Changelog:** [`2026.04.24.0...2026.04.24.1`](https://github.com/juspay/connector-service/compare/2026.04.24.0...2026.04.24.1)

- - -

## 2026.04.24.0

### Features

- **connector:** [iMerchant Solutions] Implement Cards Non-3DS Flow ([#601](https://github.com/juspay/connector-service/pull/601)) ([`205fcea`](https://github.com/juspay/connector-service/commit/205fcea70b8205d5f2a7f3299921efe27b848b08))

**Full Changelog:** [`2026.04.23.0...2026.04.24.0`](https://github.com/juspay/connector-service/compare/2026.04.23.0...2026.04.24.0)

- - -

## 2026.04.23.0

### Features

- **connector:**
  - Implement INCREMENTAL_AUTH for novalnet ([#1111](https://github.com/juspay/connector-service/pull/1111)) ([`a97df3d`](https://github.com/juspay/connector-service/commit/a97df3dd1b0b7ff1a33597980df8d1bf74834797))
  - Implement INCREMENTAL_AUTH for worldpay ([#1103](https://github.com/juspay/connector-service/pull/1103)) ([`ce924db`](https://github.com/juspay/connector-service/commit/ce924db758055fd58829577135ffaaac4278ed68))
  - Add wallet, netbanking flows for Razorpay ([#1093](https://github.com/juspay/connector-service/pull/1093)) ([`4590e18`](https://github.com/juspay/connector-service/commit/4590e18b6ee7ad6e9b8a23dac28507ae8e7b0ef7))
  - Implement INCREMENTAL_AUTH for adyen ([#1108](https://github.com/juspay/connector-service/pull/1108)) ([`5afb1a8`](https://github.com/juspay/connector-service/commit/5afb1a8595d61f8550647cd4b7ee88430b7ebec2))

### Bug Fixes

- Added RAPYD FISERV iand Nexi Nets n params patch ([#1096](https://github.com/juspay/connector-service/pull/1096)) ([`7f9cfcf`](https://github.com/juspay/connector-service/commit/7f9cfcfa0b8cdc084fae0ed54e697db70136a8ab))
- Remove IntegrationError::not_implemented helper ([#1157](https://github.com/juspay/connector-service/pull/1157)) ([`50b1065`](https://github.com/juspay/connector-service/commit/50b10658c00a1f794190497bbf77b98ede43659c))

### Refactors

- **connector:** Handle redirect response, extract amount from captures/authorizations, and fix refund sync deserialization ([#1122](https://github.com/juspay/connector-service/pull/1122)) ([`357046c`](https://github.com/juspay/connector-service/commit/357046c8e36d2b9e292774af0cb7df51dd970403))

**Full Changelog:** [`2026.04.22.0...2026.04.23.0`](https://github.com/juspay/connector-service/compare/2026.04.22.0...2026.04.23.0)

- - -

## 2026.04.22.0

### Features

- **connector:**
  - Implement INCREMENTAL_AUTH for cybersource ([#1109](https://github.com/juspay/connector-service/pull/1109)) ([`8001714`](https://github.com/juspay/connector-service/commit/800171447474c9e2031416d89e35d10f4086d4a7))
  - Implement INCREMENTAL_AUTH for trustpayments ([#1119](https://github.com/juspay/connector-service/pull/1119)) ([`2e3cf14`](https://github.com/juspay/connector-service/commit/2e3cf147f32e7f2713301bd03c154e36bef62d5e))

**Full Changelog:** [`2026.04.21.1...2026.04.22.0`](https://github.com/juspay/connector-service/compare/2026.04.21.1...2026.04.22.0)

- - -

## 2026.04.21.1

### Features

- **connector:** Implement INCREMENTAL_AUTH for shift4 ([#1123](https://github.com/juspay/connector-service/pull/1123)) ([`f083b6b`](https://github.com/juspay/connector-service/commit/f083b6b4c05acd54e2e19e9f936bb170545f1728))
- **paypal:** Implement ApplePay wallet support ([#1047](https://github.com/juspay/connector-service/pull/1047)) ([`3cc3074`](https://github.com/juspay/connector-service/commit/3cc30744a4e787afc9f88167c0b79536cb6be567))
- **trustpayments:** Implement ApplePay wallet support ([#1046](https://github.com/juspay/connector-service/pull/1046)) ([`e09a060`](https://github.com/juspay/connector-service/commit/e09a060d82e91feeed7c88ffe0818481e4feaf7d))
- Update method to non optional string, req, res as string instead of json object as per ckh ([#1156](https://github.com/juspay/connector-service/pull/1156)) ([`3f5dcf0`](https://github.com/juspay/connector-service/commit/3f5dcf05ac5e561f8ee53defc0021db179f3a437))

### Refactors

- **connectors:** Reclassify not_implemented → NotSupported for gateway-unsupported features ([#1152](https://github.com/juspay/connector-service/pull/1152)) ([`efa2421`](https://github.com/juspay/connector-service/commit/efa2421e9d8635c19f515ce6c547c7eae8c0338e))
- Webhook resource id granular - two step (parseEvent and handleEvent) ([#1025](https://github.com/juspay/connector-service/pull/1025)) ([`59d3a57`](https://github.com/juspay/connector-service/commit/59d3a57e08727945362d916585a90935a375ef3b))

**Full Changelog:** [`2026.04.21.0...2026.04.21.1`](https://github.com/juspay/connector-service/compare/2026.04.21.0...2026.04.21.1)

- - -

## 2026.04.21.0

### Features

- **airwallex:** Implement SetupRecurring via PaymentConsent ([#1091](https://github.com/juspay/connector-service/pull/1091)) ([`c258486`](https://github.com/juspay/connector-service/commit/c258486bf97723e1bec5175b8e54171a32116d83))
- **connector:**
  - Implement SetupRecurring for shift4 ([#1079](https://github.com/juspay/connector-service/pull/1079)) ([`846fc79`](https://github.com/juspay/connector-service/commit/846fc79da155198e8e7d9668be26b0aebd4cb024))
  - Implement SetupRecurring for globalpay ([#1078](https://github.com/juspay/connector-service/pull/1078)) ([`5ebcaa0`](https://github.com/juspay/connector-service/commit/5ebcaa084a025ea98726dc027529386c8a4c21d4))
  - Implement SetupRecurring for nexinets ([#1084](https://github.com/juspay/connector-service/pull/1084)) ([`190d88b`](https://github.com/juspay/connector-service/commit/190d88bc5d6c9c5415c17455c8f35cf7f8750a59))
  - Implement SetupRecurring for Nuvei ([#1077](https://github.com/juspay/connector-service/pull/1077)) ([`834f904`](https://github.com/juspay/connector-service/commit/834f9045b8784a277fee441e73a61b7533430199))
  - Implement SetupRecurring for powertranz ([#1083](https://github.com/juspay/connector-service/pull/1083)) ([`e23e940`](https://github.com/juspay/connector-service/commit/e23e94031678b16dcac5729332e4f503ab7d5937))
  - Implement INCREMENTAL_AUTH for worldpayvantiv ([#1117](https://github.com/juspay/connector-service/pull/1117)) ([`edbd222`](https://github.com/juspay/connector-service/commit/edbd2226c41529050958c65a85e48b5dd81bc6fb))
- **payu:** Implement Authorize, PSync, Capture, Void, Refund, RSync flows with UPI, Wallet, and Netbanking support ([#1067](https://github.com/juspay/connector-service/pull/1067)) ([`6b03fd2`](https://github.com/juspay/connector-service/commit/6b03fd2a4fcd3fa2268d72966a6fbcffef29b86a))
- Add PINELABS_ONLINE payment gateway connector with Card and UPI support ([#795](https://github.com/juspay/connector-service/pull/795)) ([`313dedb`](https://github.com/juspay/connector-service/commit/313dedb96f5964776e1e1110028b298a8e259c65))
- Pattern updation ([#1150](https://github.com/juspay/connector-service/pull/1150)) ([`e441ed7`](https://github.com/juspay/connector-service/commit/e441ed7180f0586827fb5471cd366c3b63b95d47))

### Bug Fixes

- Add vault proxy card details object to fix external vault proxy flow ([#801](https://github.com/juspay/connector-service/pull/801)) ([`2dcbcf7`](https://github.com/juspay/connector-service/commit/2dcbcf76ff0411d8718172ab9e30c5be9688349e))
- Reclassify documented connector support gaps ([#1039](https://github.com/juspay/connector-service/pull/1039)) ([`8894b8f`](https://github.com/juspay/connector-service/commit/8894b8fec6cf9f2e19e2c7d426ed101384735026))

### Miscellaneous Tasks

- Change Sanlammultidata connector name to Sanlam ([#1146](https://github.com/juspay/connector-service/pull/1146)) ([`e98cdb4`](https://github.com/juspay/connector-service/commit/e98cdb48efb8080e098891e2fdd92167a3b5d0a9))

**Full Changelog:** [`2026.04.20.0...2026.04.21.0`](https://github.com/juspay/connector-service/compare/2026.04.20.0...2026.04.21.0)

- - -

## 2026.04.20.0

### Features

- **cashfree:** Implement all flows with wallet, UPI, and netbanking support ([#1092](https://github.com/juspay/connector-service/pull/1092)) ([`dbcf891`](https://github.com/juspay/connector-service/commit/dbcf8910d2b20c265964f23ca9ac8279c407050f))
- **connector:**
  - Add Sanlammultidata connector with Kafka based request publish and EFT bank debit payment method ([#1027](https://github.com/juspay/connector-service/pull/1027)) ([`658bb40`](https://github.com/juspay/connector-service/commit/658bb400b5f409ecd4d91fbaa687e2c52c09f985))
  - Implement SetupRecurring for Finix ([#1069](https://github.com/juspay/connector-service/pull/1069)) ([`618842a`](https://github.com/juspay/connector-service/commit/618842a656692c4de65bf20146a72064ee7d960a))
  - Implement SetupRecurring for TrustPay ([#1063](https://github.com/juspay/connector-service/pull/1063)) ([`a7959c3`](https://github.com/juspay/connector-service/commit/a7959c3ac971d9f427a1a49653d7385d8c340054))
  - Implement SetupRecurring for NMI ([#1060](https://github.com/juspay/connector-service/pull/1060)) ([`48437cd`](https://github.com/juspay/connector-service/commit/48437cd7af52348ae80bc8d082409b2d5f49ee5a))
- **dlocal:** Implement SetupRecurring (SetupMandate) flow ([#1064](https://github.com/juspay/connector-service/pull/1064)) ([`92ebf92`](https://github.com/juspay/connector-service/commit/92ebf92a09da0561114e69a9b32f7d39a7d18a12))
- Update event config to reflect hs clickhouse table ([#1100](https://github.com/juspay/connector-service/pull/1100)) ([`2601e5b`](https://github.com/juspay/connector-service/commit/2601e5b205d7368c147f0c086077828a311e7dd7))

### Bug Fixes

- **ci:**
  - Sdk build optimization ([#1101](https://github.com/juspay/connector-service/pull/1101)) ([`b8241de`](https://github.com/juspay/connector-service/commit/b8241de3401a5f390ba8cbc7bc30bf69ddc25ce3))
  - Use hyperswitch bot to commit formatted changes ([#1141](https://github.com/juspay/connector-service/pull/1141)) ([`399db13`](https://github.com/juspay/connector-service/commit/399db13f7dc9e998d49e2975de3623d676e59c28))
  - Run auto-fix CI check for both human and bot PRs ([#1142](https://github.com/juspay/connector-service/pull/1142)) ([`0119966`](https://github.com/juspay/connector-service/commit/0119966f5c2fb9e6362c8948a6c260688cf9a70f))
  - Fix kotlin proto error ([#1143](https://github.com/juspay/connector-service/pull/1143)) ([`ee722f2`](https://github.com/juspay/connector-service/commit/ee722f275b68715cfe8de4df1eb6aa72a7d0dc3f))
- **connector:** [elavon] fixed elavon currency issue and error parsing ([#1138](https://github.com/juspay/connector-service/pull/1138)) ([`e6812b8`](https://github.com/juspay/connector-service/commit/e6812b880df52e44d54f68de391cb9e98f35124b))

**Full Changelog:** [`2026.04.17.0...2026.04.20.0`](https://github.com/juspay/connector-service/compare/2026.04.17.0...2026.04.20.0)

- - -

## 2026.04.17.0

### Features

- **examples:** Change json to typed examples ([#1026](https://github.com/juspay/connector-service/pull/1026)) ([`e6dafee`](https://github.com/juspay/connector-service/commit/e6dafeea87942772f2732f22f87c34011ae8d126))

### Bug Fixes

- **connector:** [cybersource] fix Microform URL and extract mandatory client library ([#1129](https://github.com/juspay/connector-service/pull/1129)) ([`c1acf81`](https://github.com/juspay/connector-service/commit/c1acf8158cc52ad582916051dd86a183ac0bf385))

### Documentation

- **readme:** Update README with refined messaging and structure ([#1118](https://github.com/juspay/connector-service/pull/1118)) ([`7019f45`](https://github.com/juspay/connector-service/commit/7019f452414793175f5b93b98286c7e0feaad9ed))
- Remove platform details in build section ([#1130](https://github.com/juspay/connector-service/pull/1130)) ([`d604e19`](https://github.com/juspay/connector-service/commit/d604e1918fde90a2370565e5d9292474ab9facb3))

**Full Changelog:** [`2026.04.16.0...2026.04.17.0`](https://github.com/juspay/connector-service/compare/2026.04.16.0...2026.04.17.0)

- - -

## 2026.04.16.0

### Features

- **connector:** [Adyen] Integrate Redirect Wallets ([#542](https://github.com/juspay/connector-service/pull/542)) ([`783b2ae`](https://github.com/juspay/connector-service/commit/783b2ae816329ae13af02d3ac1334e570894a5ae))

### Bug Fixes

- Remove raw connector response logging ([#1098](https://github.com/juspay/connector-service/pull/1098)) ([`bd15a55`](https://github.com/juspay/connector-service/commit/bd15a55018ccbc3880e708d221f4f3048dad8386))

### Miscellaneous Tasks

- **demo:** Demo ([#1074](https://github.com/juspay/connector-service/pull/1074)) ([`8730541`](https://github.com/juspay/connector-service/commit/8730541bd5b6f1e144ac297e52db907108ecff97))

**Full Changelog:** [`2026.04.15.0...2026.04.16.0`](https://github.com/juspay/connector-service/compare/2026.04.15.0...2026.04.16.0)

- - -

## 2026.04.15.0

### Features

- **connector:**
  - Implement CreateClientAuthenticationToken for PayPal ([#976](https://github.com/juspay/connector-service/pull/976)) ([`db23f2b`](https://github.com/juspay/connector-service/commit/db23f2bde53fc219b82ee2bdcc43ef6b9d571398))
  - Implement OrderCreate for rapyd ([#951](https://github.com/juspay/connector-service/pull/951)) ([`eae91a1`](https://github.com/juspay/connector-service/commit/eae91a1ee7e2e580aa0fa00a68c050c7e11200e9))
- **skills:** Add demo-integration skill for Hyperswitch Prism ([#1072](https://github.com/juspay/connector-service/pull/1072)) ([`5d7e483`](https://github.com/juspay/connector-service/commit/5d7e483b14b3a936f2131226754cb73df93388c3))

### Bug Fixes

- **connector:** [Adyen] Wallet Redirect Psync ([#772](https://github.com/juspay/connector-service/pull/772)) ([`717c5c4`](https://github.com/juspay/connector-service/commit/717c5c4accec871fed36ca415f77c0ab312e7027))
- Add Open Banking in PaymentMethodType ([#1076](https://github.com/juspay/connector-service/pull/1076)) ([`71fcc81`](https://github.com/juspay/connector-service/commit/71fcc81f627c63c4cdc42a8d55eb73f257e3b4c5))

### Refactors

- **connector:** Added merchantConsumerReference & webhooksUrl in PPRO ([#985](https://github.com/juspay/connector-service/pull/985)) ([`531da38`](https://github.com/juspay/connector-service/commit/531da386db916acc0d0207e787b276f210b9a4aa))

### Miscellaneous Tasks

- Fix release binary ([#1087](https://github.com/juspay/connector-service/pull/1087)) ([`0975bfc`](https://github.com/juspay/connector-service/commit/0975bfcedc2e5d4e4dd6762543538b1111e96612))

**Full Changelog:** [`2026.04.14.0...2026.04.15.0`](https://github.com/juspay/connector-service/compare/2026.04.14.0...2026.04.15.0)

- - -

## 2026.04.14.0

### Features

- **client:** Add MTLS support to client builder ([#790](https://github.com/juspay/connector-service/pull/790)) ([`a8b7b0e`](https://github.com/juspay/connector-service/commit/a8b7b0e5e09df0959e2316669a7ad90f4d14209d))
- **connector:**
  - Implement CreateClientAuthenticationToken for Nexinets ([#990](https://github.com/juspay/connector-service/pull/990)) ([`4f25614`](https://github.com/juspay/connector-service/commit/4f256142f4b0682113e33bd32c2c6e708d0e42eb))
  - Implement CreateClientAuthenticationToken for Shift4 ([#978](https://github.com/juspay/connector-service/pull/978)) ([`f0ab711`](https://github.com/juspay/connector-service/commit/f0ab711ec3948a2959a76dea68314e62ba745699))
  - Implement CreateClientAuthenticationToken for Payload ([#988](https://github.com/juspay/connector-service/pull/988)) ([`05bfbbc`](https://github.com/juspay/connector-service/commit/05bfbbc51daa3a494f77e3ba440dd6a4269f8e4b))
  - Implement CreateClientAuthenticationToken for Mollie ([#977](https://github.com/juspay/connector-service/pull/977)) ([`151305e`](https://github.com/juspay/connector-service/commit/151305e04781ac7ba1306a975c6b36240ee03c48))
- **connectors:** Add per-wallet Indian variants ([#891](https://github.com/juspay/connector-service/pull/891)) ([`f57ace5`](https://github.com/juspay/connector-service/commit/f57ace53f216c97720d613399bea1490c64c093e))

### Bug Fixes

- **ci:** Strip .rs extension from connector names ([#1033](https://github.com/juspay/connector-service/pull/1033)) ([`b2f9aa4`](https://github.com/juspay/connector-service/commit/b2f9aa426bcfa32f2c55bb6c858a298c8443fafb))

### Documentation

- **compliance:** Fix grammar and spelling in compliance.md ([#1041](https://github.com/juspay/connector-service/pull/1041)) ([`e63d309`](https://github.com/juspay/connector-service/commit/e63d30990b99a9851e35d7b464ccdeac76831a83))
- **sdk:** FFI performance findings — boundary-crossing overhead across SDKs ([#1038](https://github.com/juspay/connector-service/pull/1038)) ([`801743b`](https://github.com/juspay/connector-service/commit/801743b0918f5630132d8f2e2dea9f8c77d67968))

### Miscellaneous Tasks

- Add skills ([#1034](https://github.com/juspay/connector-service/pull/1034)) ([`c9ee01c`](https://github.com/juspay/connector-service/commit/c9ee01c1876d7e5803407b401f33d5b067f6c024))
- Context 7 setup ([#1035](https://github.com/juspay/connector-service/pull/1035)) ([`069178c`](https://github.com/juspay/connector-service/commit/069178cf4396ace9bb3e4b592991bdcad2c57fec))
- Update package ([#1042](https://github.com/juspay/connector-service/pull/1042)) ([`90f79ce`](https://github.com/juspay/connector-service/commit/90f79ce8f81a88b32208fcb79066e5bafa595533))

**Full Changelog:** [`2026.04.13.0...2026.04.14.0`](https://github.com/juspay/connector-service/compare/2026.04.13.0...2026.04.14.0)

- - -

## 2026.04.13.0

### Features

- **connector:**
  - Implement Google Pay (encrypted) flow for JPMorgan connector ([#886](https://github.com/juspay/connector-service/pull/886)) ([`3f23341`](https://github.com/juspay/connector-service/commit/3f2334148bf3a6ff0e0ef55c8d7df81356f43e6d))
  - Implement OrderCreate for nuvei ([#943](https://github.com/juspay/connector-service/pull/943)) ([`7c12d43`](https://github.com/juspay/connector-service/commit/7c12d43e36d4c346e98d48b692e8b780776cada5))
  - Implement CreateClientAuthenticationToken for Nexixpay ([#991](https://github.com/juspay/connector-service/pull/991)) ([`4e2e852`](https://github.com/juspay/connector-service/commit/4e2e852433526d3788f9f9d7b6872d1e6938e433))
- **payouts:** Add owner to payout files ([#1021](https://github.com/juspay/connector-service/pull/1021)) ([`b1044ef`](https://github.com/juspay/connector-service/commit/b1044ef85ac36be0958526b4629b1f8f1b64232d))

### Bug Fixes

- **nmi:** Remove currency and merchant_defined_fields from post-redirect authorize ([#1029](https://github.com/juspay/connector-service/pull/1029)) ([`2b40c2c`](https://github.com/juspay/connector-service/commit/2b40c2cd45b72616869e2ed2abb7430acf617e7f))

### Performance

- **ci:** Overhaul CI pipeline with path filtering, fast-fail ordering, and optimizations ([#1018](https://github.com/juspay/connector-service/pull/1018)) ([`9e2ecbf`](https://github.com/juspay/connector-service/commit/9e2ecbf499cacc1c30a1ff0dde75cd6e5264a98d))

### Refactors

- Move internal pm token into payment_method_data enum ([#1010](https://github.com/juspay/connector-service/pull/1010)) ([`70e0883`](https://github.com/juspay/connector-service/commit/70e0883df27d04b6102b4c6f522baa172ea93c83))

### Documentation

- Payment method ([#1028](https://github.com/juspay/connector-service/pull/1028)) ([`a029670`](https://github.com/juspay/connector-service/commit/a0296707ee218ca6d08a0362d5879ffab5e2b154))

### Miscellaneous Tasks

- Clean sdk readme ([#1030](https://github.com/juspay/connector-service/pull/1030)) ([`dcb4d52`](https://github.com/juspay/connector-service/commit/dcb4d52200cfba40bf14f839d716614378be92b8))

**Full Changelog:** [`2026.04.10.0...2026.04.13.0`](https://github.com/juspay/connector-service/compare/2026.04.10.0...2026.04.13.0)

- - -

## 2026.04.10.0

### Features

- **connector:**
  - Implement OrderCreate for paypal ([#941](https://github.com/juspay/connector-service/pull/941)) ([`95842c7`](https://github.com/juspay/connector-service/commit/95842c7f162099fbc091f4865c06495e04d8da97))
  - Implement OrderCreate for adyen ([#955](https://github.com/juspay/connector-service/pull/955)) ([`b42ca6f`](https://github.com/juspay/connector-service/commit/b42ca6f36232a0da6d8fa0a362781352f3e4a142))
  - Implement CreateClientAuthenticationToken for Multisafepay ([#989](https://github.com/juspay/connector-service/pull/989)) ([`3c95279`](https://github.com/juspay/connector-service/commit/3c95279e6660a6711a38d5f85413affc56b4a7de))
  - Implement CreateClientAuthenticationToken for Datatrans ([#982](https://github.com/juspay/connector-service/pull/982)) ([`85a835a`](https://github.com/juspay/connector-service/commit/85a835af228cc89597d758e7702e54b44a636e45))
- **shared:** Consolidate ClientAuthenticationToken shared types for batch 2 connectors ([#1023](https://github.com/juspay/connector-service/pull/1023)) ([`0af1179`](https://github.com/juspay/connector-service/commit/0af11797d06cec289fdac9255324ff4b45731c3b))

### Bug Fixes

- **redsys:** Add metadata fallback for ds_merchant_order ([#1019](https://github.com/juspay/connector-service/pull/1019)) ([`466be19`](https://github.com/juspay/connector-service/commit/466be1953a7e2b843c2531efd7842f3b6de0cccf))

### Miscellaneous Tasks

- Fix build issue ([#1017](https://github.com/juspay/connector-service/pull/1017)) ([`46b3524`](https://github.com/juspay/connector-service/commit/46b35240def861e20427ae30a26cbf840732d40e))

**Full Changelog:** [`2026.04.09.0...2026.04.10.0`](https://github.com/juspay/connector-service/compare/2026.04.09.0...2026.04.10.0)

- - -

## 2026.04.09.0

### Features

- **smoke-tests:** Implement deterministic smoke test coverage with consistent behavior across all SDKs ([#953](https://github.com/juspay/connector-service/pull/953)) ([`90abad4`](https://github.com/juspay/connector-service/commit/90abad4162da9991cfc74ecf13c1356cb957c8c1))

**Full Changelog:** [`2026.04.08.2...2026.04.09.0`](https://github.com/juspay/connector-service/compare/2026.04.08.2...2026.04.09.0)

- - -

## 2026.04.08.2

### Miscellaneous Tasks

- Fix build issue ([#1013](https://github.com/juspay/connector-service/pull/1013)) ([`15cc9c5`](https://github.com/juspay/connector-service/commit/15cc9c585e2b0be0f0736bdd4e6058d85ece788b))

**Full Changelog:** [`2026.04.08.1...2026.04.08.2`](https://github.com/juspay/connector-service/compare/2026.04.08.1...2026.04.08.2)

- - -

## 2026.04.08.1

### Features

- **connector:**
  - [redsys] add 3ds exemption flow (no3ds) ([#641](https://github.com/juspay/connector-service/pull/641)) ([`7c01eec`](https://github.com/juspay/connector-service/commit/7c01eecf0b27ad3b8e20ce89d3ad744bab00d2ad))
  - [TrustPayments] implement GooglePay decrypted token flow ([#932](https://github.com/juspay/connector-service/pull/932)) ([`925da08`](https://github.com/juspay/connector-service/commit/925da08162a158718b511af139e9d78351350706))
  - Implement CreateClientAuthenticationToken for Bluesnap ([#959](https://github.com/juspay/connector-service/pull/959)) ([`0b1e795`](https://github.com/juspay/connector-service/commit/0b1e7958a67163caad61ce729a913cb66792ef23))
  - Implement CreateClientAuthenticationToken for Jpmorgan ([#966](https://github.com/juspay/connector-service/pull/966)) ([`c231dcd`](https://github.com/juspay/connector-service/commit/c231dcd7803e307b4fc5aefcc400acb080cae5f2))
  - Implement CreateClientAuthenticationToken for Billwerk ([#967](https://github.com/juspay/connector-service/pull/967)) ([`5072a87`](https://github.com/juspay/connector-service/commit/5072a87fc66e1d228f9fc6f306885f5612b07868))
  - Implement CreateClientAuthenticationToken for Rapyd ([#960](https://github.com/juspay/connector-service/pull/960)) ([`3c3c6e9`](https://github.com/juspay/connector-service/commit/3c3c6e9ad9c8cedd50c69a232467c4aef0ffbb94))
  - Implement CreateClientAuthenticationToken for Cybersource ([#952](https://github.com/juspay/connector-service/pull/952)) ([`c5e804b`](https://github.com/juspay/connector-service/commit/c5e804be540ae759c8b23875b40a363a8e20c687))
  - Implement CreateClientAuthenticationToken for Nuvei ([#954](https://github.com/juspay/connector-service/pull/954)) ([`a3ec7d8`](https://github.com/juspay/connector-service/commit/a3ec7d8a7398b3a2b9db3ff3ced501dd97ca234d))
  - Implement CreateClientAuthenticationToken for Adyen ([#948](https://github.com/juspay/connector-service/pull/948)) ([`8c4bea3`](https://github.com/juspay/connector-service/commit/8c4bea319067f430d47561256d87905060458309))
- **paysafe:** Add GooglePay payment method support ([#874](https://github.com/juspay/connector-service/pull/874)) ([`4d26e65`](https://github.com/juspay/connector-service/commit/4d26e6527a8464d5257cdc97ac91b5723b7e8a24))
- **razorpay:** Add Netbanking payment method support ([#890](https://github.com/juspay/connector-service/pull/890)) ([`008d6ae`](https://github.com/juspay/connector-service/commit/008d6ae83cb6ab05150a37291449622150789ef4))
- **shared:** Consolidate ClientAuthenticationToken shared types for all connectors ([#1002](https://github.com/juspay/connector-service/pull/1002)) ([`03e9fab`](https://github.com/juspay/connector-service/commit/03e9fab77a23076451fc29248a8858d6d24f94c3))
- Add connector_order_id field to Authorize proto and migrate connectors ([#980](https://github.com/juspay/connector-service/pull/980)) ([`ea4e563`](https://github.com/juspay/connector-service/commit/ea4e563488ff9a3f4d4c148922ac61434606ea74))
- Remove duplicate pmtoken at top level in proto ([#757](https://github.com/juspay/connector-service/pull/757)) ([`e3a0c5b`](https://github.com/juspay/connector-service/commit/e3a0c5b44b49cf7bd6c5276d1bcba532dd5e57e5))

### Bug Fixes

- **connector:**
  - [PayPal] implement GooglePay decrypted token flow ([#930](https://github.com/juspay/connector-service/pull/930)) ([`ab145d4`](https://github.com/juspay/connector-service/commit/ab145d494243caef819ff364e332ae0a124228ed))
  - [Truelayer] Change payment method type from OpenBankingUK to OpenBanking ([#964](https://github.com/juspay/connector-service/pull/964)) ([`fa41a45`](https://github.com/juspay/connector-service/commit/fa41a45111f0b52e2478d9611a3d77f1e6aa3ede))
- **errors:** Unify error_code and preserve ConnectorError fields at FFI boundary ([#1009](https://github.com/juspay/connector-service/pull/1009)) ([`1bb97fb`](https://github.com/juspay/connector-service/commit/1bb97fbc8ad5a0a01cffaad332794a78c71e8842))

### Documentation

- Sync documentation to hyperswitch-docs integration-space ([#998](https://github.com/juspay/connector-service/pull/998)) ([`3d5a9c6`](https://github.com/juspay/connector-service/commit/3d5a9c6af316604c67bd7133f5d6985e2ead87cf))

### Miscellaneous Tasks

- **readme:**
  - Update js SDK readme ([#1005](https://github.com/juspay/connector-service/pull/1005)) ([`0916c59`](https://github.com/juspay/connector-service/commit/0916c59a4eb543dc73345e6bb6c7daac4db183f0))
  - Update Python SDK README.md ([#1006](https://github.com/juspay/connector-service/pull/1006)) ([`f156edd`](https://github.com/juspay/connector-service/commit/f156eddd0a49399cc0a37833a8ef299de4d34659))
- Add publish command ci ([#997](https://github.com/juspay/connector-service/pull/997)) ([`9e4ca74`](https://github.com/juspay/connector-service/commit/9e4ca746cbc9e52cd7b1c0a1e061685c570a60a6))
- Add publish command ci ([#1000](https://github.com/juspay/connector-service/pull/1000)) ([`322ba37`](https://github.com/juspay/connector-service/commit/322ba373efad8e60fd0370ba54fa9fb95c5885a9))
- Fix release ([#1003](https://github.com/juspay/connector-service/pull/1003)) ([`159c50f`](https://github.com/juspay/connector-service/commit/159c50f589a7fb12d5f2da92535c194bad7c737e))
- Add llm folder ([#1008](https://github.com/juspay/connector-service/pull/1008)) ([`25cfdc9`](https://github.com/juspay/connector-service/commit/25cfdc91cda0390be379d4117ed3c189cf189aca))
- Add llm folder ([#1011](https://github.com/juspay/connector-service/pull/1011)) ([`c427264`](https://github.com/juspay/connector-service/commit/c4272640405129266378e05303a87d3467601fc6))

**Full Changelog:** [`2026.04.08.0...2026.04.08.1`](https://github.com/juspay/connector-service/compare/2026.04.08.0...2026.04.08.1)

- - -

## 2026.04.08.0

### Features

- **connector:** Implement CreateClientAuthenticationToken for Globalpay ([#957](https://github.com/juspay/connector-service/pull/957)) ([`dd456e9`](https://github.com/juspay/connector-service/commit/dd456e9ae4b69a2c566f3ebf9c17a7064d82b7b7))
- Add proxy cache logic to all httpclient of sdk, previously each… ([#859](https://github.com/juspay/connector-service/pull/859)) ([`090d520`](https://github.com/juspay/connector-service/commit/090d520efd18a6f405e0885e0001005eeff626e1))

### Miscellaneous Tasks

- Add publish command ci ([#975](https://github.com/juspay/connector-service/pull/975)) ([`1c0d177`](https://github.com/juspay/connector-service/commit/1c0d1777d4343bffe123d0d26fc86e07d6384a2e))

**Full Changelog:** [`2026.04.07.1...2026.04.08.0`](https://github.com/juspay/connector-service/compare/2026.04.07.1...2026.04.08.0)

- - -

## 2026.04.07.1

### Features

- **tests:** Comprehensive connector test harness with 57 connectors, 22 suites, and credential masking ([#771](https://github.com/juspay/connector-service/pull/771)) ([`74b8f0d`](https://github.com/juspay/connector-service/commit/74b8f0de7a8e612934d77901dce81b8a0e32de7b))

### Bug Fixes

- Unify errorcodes, errrohandling in same doc ([#933](https://github.com/juspay/connector-service/pull/933)) ([`5d737a5`](https://github.com/juspay/connector-service/commit/5d737a51593f8e3361d7231b6518cb549364fabc))
- Remove rust release pipeline for package ([#971](https://github.com/juspay/connector-service/pull/971)) ([`850324d`](https://github.com/juspay/connector-service/commit/850324d9b33b34f9c565f9c52459a7e9736ec774))

### Miscellaneous Tasks

- Add publish command ci ([#974](https://github.com/juspay/connector-service/pull/974)) ([`c2af0f4`](https://github.com/juspay/connector-service/commit/c2af0f42a4e4ffd5e353d7fd89e105e3c900f9c9))

**Full Changelog:** [`2026.04.07.0...2026.04.07.1`](https://github.com/juspay/connector-service/compare/2026.04.07.0...2026.04.07.1)

- - -

## 2026.04.07.0

### Refactors

- **docs:**
  - Remove services.desc and manifest.json from docs generation ([#940](https://github.com/juspay/connector-service/pull/940)) ([`33dc492`](https://github.com/juspay/connector-service/commit/33dc492a44d6843c7cda24771d356a6549499f55))
  - Auto update docs in CI check itself ([#942](https://github.com/juspay/connector-service/pull/942)) ([`b492c3f`](https://github.com/juspay/connector-service/commit/b492c3ff559d9f2b99ad69fa1f68b124498425bc))

### Miscellaneous Tasks

- Add publish command ([#945](https://github.com/juspay/connector-service/pull/945)) ([`8a77eaa`](https://github.com/juspay/connector-service/commit/8a77eaae9e0232aeacf1b8d2dc0a059619829927))
- Resolve manual docs ([#935](https://github.com/juspay/connector-service/pull/935)) ([`9840d0f`](https://github.com/juspay/connector-service/commit/9840d0f819284015f3aa94e996c396add0dee31d))

**Full Changelog:** [`2026.04.06.1...2026.04.07.0`](https://github.com/juspay/connector-service/compare/2026.04.06.1...2026.04.07.0)

- - -

## 2026.04.06.1

### Features

- **connector:** [Trustly] Implement Trustly flows ([#752](https://github.com/juspay/connector-service/pull/752)) ([`981a52b`](https://github.com/juspay/connector-service/commit/981a52bd3c64b38d5df56d303a4611b01ce46099))
- Stripe pm token ([#776](https://github.com/juspay/connector-service/pull/776)) ([`447a3b7`](https://github.com/juspay/connector-service/commit/447a3b713135e9ae7b72abf02062eda26cf78e21))
- Rename connectortransformationerror to connectorerror and connector 4xx and 5xx as connectorerror exception in sdk ([#928](https://github.com/juspay/connector-service/pull/928)) ([`93cab32`](https://github.com/juspay/connector-service/commit/93cab32440bb2fabebecb26c04e5944f632529b5))

### Bug Fixes

- Avoid panic when kafka is not available during start up with event enabled config set ([#887](https://github.com/juspay/connector-service/pull/887)) ([`41a7c5a`](https://github.com/juspay/connector-service/commit/41a7c5a2970eec7e3dc271d19afbf461a96fa99b))
- Authorize error inconsistency and remove ApplicationErrorResponse ([#892](https://github.com/juspay/connector-service/pull/892)) ([`bdb8635`](https://github.com/juspay/connector-service/commit/bdb8635d4707700c2f4bfcc716583fca9922deaf))

### Refactors

- **client:** Refactor rust connector client ([#939](https://github.com/juspay/connector-service/pull/939)) ([`6edb68c`](https://github.com/juspay/connector-service/commit/6edb68c141d67082f4c64ec8ef1c2e65219f2d21))
- **docs:** Update all_connector.md for newly added flows ([#929](https://github.com/juspay/connector-service/pull/929)) ([`64bdb09`](https://github.com/juspay/connector-service/commit/64bdb092221484c91baca470bd60ddb1873d9ea3))

### Documentation

- Clarify first-payment non-PCI client auth flow ([#938](https://github.com/juspay/connector-service/pull/938)) ([`870337e`](https://github.com/juspay/connector-service/commit/870337ebb78fefb22999036f1ae92d8575ea4c57))

**Full Changelog:** [`2026.04.06.0...2026.04.06.1`](https://github.com/juspay/connector-service/compare/2026.04.06.0...2026.04.06.1)

- - -

## 2026.04.06.0

### Features

- **connector:**
  - Implement MIT for dlocal ([#878](https://github.com/juspay/connector-service/pull/878)) ([`63d1d55`](https://github.com/juspay/connector-service/commit/63d1d55cd67f1bab181d0c90fbd5d79abf16d63b))
  - Implement MIT for Billwerk ([#871](https://github.com/juspay/connector-service/pull/871)) ([`878de3f`](https://github.com/juspay/connector-service/commit/878de3f8e9c328ec9b0987a2afbb8f0d069a3a83))
  - Implement BankDebit for payload ([#873](https://github.com/juspay/connector-service/pull/873)) ([`2f1e86a`](https://github.com/juspay/connector-service/commit/2f1e86a9253d00475f80e4b7b570047e34c5b90a))
  - Implement BankDebit for dlocal ([#889](https://github.com/juspay/connector-service/pull/889)) ([`ff25fc7`](https://github.com/juspay/connector-service/commit/ff25fc75a6fe7fefcb8359ed18c2f930e00d9e5b))
  - Implement MIT and CreateCustomer for shift4 ([#882](https://github.com/juspay/connector-service/pull/882)) ([`2809784`](https://github.com/juspay/connector-service/commit/2809784065f1d229e2419a8cd2bb5488da297d5f))
  - [Bluesnap] implement BankDebit (ACH + SEPA) with PSync alt-transactions routing ([#875](https://github.com/juspay/connector-service/pull/875)) ([`2fb4f37`](https://github.com/juspay/connector-service/commit/2fb4f377602c434ce5c16df26e0a0573325d9a84))
  - Implement BankDebit for multisafepay ([#869](https://github.com/juspay/connector-service/pull/869)) ([`6d984ec`](https://github.com/juspay/connector-service/commit/6d984ec9cc6159687a1a8325356ed805cfc7e50b))

### Refactors

- **connector:** Added PproConfig ([#893](https://github.com/juspay/connector-service/pull/893)) ([`0043d77`](https://github.com/juspay/connector-service/commit/0043d778fd7436ad21ae1fdb2a565add16fde7b8))

**Full Changelog:** [`2026.04.03.0...2026.04.06.0`](https://github.com/juspay/connector-service/compare/2026.04.03.0...2026.04.06.0)

- - -

## 2026.04.03.0

### Features

- **connector:** Add config specific to Itaubank ([#864](https://github.com/juspay/connector-service/pull/864)) ([`7ccb6df`](https://github.com/juspay/connector-service/commit/7ccb6df05b27af25c200566454e55e8ea5f97f69))
- Split connectorerror to connectorrequesterror and connectorresponseerror ([#765](https://github.com/juspay/connector-service/pull/765)) ([`d201c67`](https://github.com/juspay/connector-service/commit/d201c67049e7254d188cdc548474101fd6174543))

### Refactors

- **auth:** Rename authentication token abstractions + implement Stripe ClientAuthentication ([#855](https://github.com/juspay/connector-service/pull/855)) ([`c9e1025`](https://github.com/juspay/connector-service/commit/c9e1025e325e83362915cdbe2b65e6bbb5f2867d))

**Full Changelog:** [`2026.04.02.0...2026.04.03.0`](https://github.com/juspay/connector-service/compare/2026.04.02.0...2026.04.03.0)

- - -

## 2026.04.02.0

### Features

- **connector:**
  - [NMI] add 3DS support for Card payments ([#760](https://github.com/juspay/connector-service/pull/760)) ([`266d7cc`](https://github.com/juspay/connector-service/commit/266d7cc3f042ff57020ab8fe278174e37ab59ef3))
  - Implement googlepay for finix ([#866](https://github.com/juspay/connector-service/pull/866)) ([`927623d`](https://github.com/juspay/connector-service/commit/927623d3f606a0876ea16077ed3fd5fa11fbe511))
  - Implement GooglePay for nmi ([#876](https://github.com/juspay/connector-service/pull/876)) ([`ed8c2cd`](https://github.com/juspay/connector-service/commit/ed8c2cd96fb42f95d057cfbe295a9d006894588e))
- **pr-reviewer:** Add scenario-aware PR review system with multi-tool skill wiring ([#792](https://github.com/juspay/connector-service/pull/792)) ([`09afd88`](https://github.com/juspay/connector-service/commit/09afd88f00611d1bbe61976c072b211dc0300b6b))

### Documentation

- Error-handling after proto change ([#821](https://github.com/juspay/connector-service/pull/821)) ([`d81557f`](https://github.com/juspay/connector-service/commit/d81557f6f232c257b29789d96bef921c7688cbb9))

**Full Changelog:** [`2026.04.01.0...2026.04.02.0`](https://github.com/juspay/connector-service/compare/2026.04.01.0...2026.04.02.0)

- - -

## 2026.04.01.0

### Features

- **client:** Add support for non-pci payment client ([#774](https://github.com/juspay/connector-service/pull/774)) ([`f044c7c`](https://github.com/juspay/connector-service/commit/f044c7cf960d368e19d0a5e7941de783b578b879))
- **connector:** [Itaubank] add payout flows ([#826](https://github.com/juspay/connector-service/pull/826)) ([`962763b`](https://github.com/juspay/connector-service/commit/962763b3db9a001a1a11e0ea9673bf21f1400561))
- **connectors:** [revolv3] add external 3ds support ([#815](https://github.com/juspay/connector-service/pull/815)) ([`253ead5`](https://github.com/juspay/connector-service/commit/253ead5b7a5fe959c1521ff88b2a2ee157fb0595))

### Refactors

- **connector:** Added pms to ForeignTryFrom<grpc_api_types::payments::PaymentMethod> ([#860](https://github.com/juspay/connector-service/pull/860)) ([`fe221f4`](https://github.com/juspay/connector-service/commit/fe221f4b2a53da848b3202e648b199da215345bf))

### Documentation

- **readme:** Add routing demo GIF with tagline ([`b07dc3a`](https://github.com/juspay/connector-service/commit/b07dc3a23a167dd997e0e08fc5ac0142a5df14a3))

### Miscellaneous Tasks

- Feature-gate superposition deps to reduce transitive dependencies ([#857](https://github.com/juspay/connector-service/pull/857)) ([`0de0cb9`](https://github.com/juspay/connector-service/commit/0de0cb9aeb0db7b01401ffae04c270ba2e3a1137))

**Full Changelog:** [`2026.03.31.0...2026.04.01.0`](https://github.com/juspay/connector-service/compare/2026.03.31.0...2026.04.01.0)

- - -

## 2026.03.31.0

### Refactors

- **connector:** Use RedirectForm::Uri instead of Form for redire… ([#811](https://github.com/juspay/connector-service/pull/811)) ([`02842f7`](https://github.com/juspay/connector-service/commit/02842f75294cc2d8a13eafe8afe9dd347a8c223f))

**Full Changelog:** [`2026.03.30.0...2026.03.31.0`](https://github.com/juspay/connector-service/compare/2026.03.30.0...2026.03.31.0)

- - -

## 2026.03.30.0

### Bug Fixes

- Restore merchant_secret fallback and webhook_uri in webhook ([#822](https://github.com/juspay/connector-service/pull/822)) ([`e849b7f`](https://github.com/juspay/connector-service/commit/e849b7f366f8b2c9f35034289e97dd758cc87011))

### Refactors

- **connector:** [Fiservcommercehub] fix card_expiry_year and access_token expiry ([#828](https://github.com/juspay/connector-service/pull/828)) ([`06e7de9`](https://github.com/juspay/connector-service/commit/06e7de9faea16f2396340e9fee0238c7608c2e1c))

**Full Changelog:** [`2026.03.27.0...2026.03.30.0`](https://github.com/juspay/connector-service/compare/2026.03.27.0...2026.03.30.0)

- - -

## 2026.03.27.0

### Features

- **core:** Implement NTID flow for Decrypted Wallet Token and also Implement for checkout connector ([#793](https://github.com/juspay/connector-service/pull/793)) ([`5cd633a`](https://github.com/juspay/connector-service/commit/5cd633a7dc8b04a3a62a605222ba9e9c29c0df0f))

### Bug Fixes

- Webhook api response trait and adyen webhook source verification ([#541](https://github.com/juspay/connector-service/pull/541)) ([`a15c291`](https://github.com/juspay/connector-service/commit/a15c291beb7671c8b276eb68f6b5b17f4d2cf0cf))

### Miscellaneous Tasks

- **rename:** Rename hs playlib ([#794](https://github.com/juspay/connector-service/pull/794)) ([`fab7753`](https://github.com/juspay/connector-service/commit/fab775303e1557aaf7ba000696ebd5d11f0c1a8c))
- Change package version ([#818](https://github.com/juspay/connector-service/pull/818)) ([`2426348`](https://github.com/juspay/connector-service/commit/242634870764a548b557688744e465819d8e19f7))

**Full Changelog:** [`2026.03.26.0...2026.03.27.0`](https://github.com/juspay/connector-service/compare/2026.03.26.0...2026.03.27.0)

- - -

## 2026.03.26.0

### Features

- **client:** Add grpc client support in js, rs, kt and py ([#764](https://github.com/juspay/connector-service/pull/764)) ([`7982ec3`](https://github.com/juspay/connector-service/commit/7982ec31e81be6e2583fa1599df45088966acfef))
- **framework:**
  - Superposition toml parsing implementation ([#591](https://github.com/juspay/connector-service/pull/591)) ([`65a07ae`](https://github.com/juspay/connector-service/commit/65a07aedd7245b62f28a627ced3e832a83621aae))
  - Added ConnectorSpecificConfig for Fiservcommercehub ([#789](https://github.com/juspay/connector-service/pull/789)) ([`7d9c7e9`](https://github.com/juspay/connector-service/commit/7d9c7e918313cf07caf995ee41b68bc4f3d24ce0))
- **payouts:** Add payout flows ([#717](https://github.com/juspay/connector-service/pull/717)) ([`965091e`](https://github.com/juspay/connector-service/commit/965091eb8c8a5029dc8d6009be9922c09fd84adc))
- [GRACE] Add skills to Hyperswitch-Prism ([#781](https://github.com/juspay/connector-service/pull/781)) ([`0b61a93`](https://github.com/juspay/connector-service/commit/0b61a93ee2633e03b69a70ea5d4a25731434173a))

### Documentation

- **README.md:** Reference org repo and minor edits ([#787](https://github.com/juspay/connector-service/pull/787)) ([`806454b`](https://github.com/juspay/connector-service/commit/806454b58fbf1a5194b6f174b615f453f205b5da))
- Restructure and enhance documentation ([#783](https://github.com/juspay/connector-service/pull/783)) ([`cc4b137`](https://github.com/juspay/connector-service/commit/cc4b137cffd6050d7ff764bf79926afc381e06bb))
- Add comprehensive SDK reference documentation for all 4 languages ([#730](https://github.com/juspay/connector-service/pull/730)) ([`3d53997`](https://github.com/juspay/connector-service/commit/3d53997b4f9468706a563c8118cfdd7e8959bde0))

**Full Changelog:** [`2026.03.25.0...2026.03.26.0`](https://github.com/juspay/connector-service/compare/2026.03.25.0...2026.03.26.0)

- - -

## 2026.03.25.0

### Features

- **payout:** Create payout flow ([#659](https://github.com/juspay/connector-service/pull/659)) ([`6f1c7f5`](https://github.com/juspay/connector-service/commit/6f1c7f51fc2a8d504c87cbcc6fc1d4f6b29833e4))

### Bug Fixes

- **connector:** [REVOLUT] amount and id fixes for revolut euler-ucs ([#778](https://github.com/juspay/connector-service/pull/778)) ([`6181a56`](https://github.com/juspay/connector-service/commit/6181a56f8be37f951d0df64731b834b9b8a3ed97))
- Migrate `connector_feature_data` mca configs to `ConnectorSpecificConfig` ([#723](https://github.com/juspay/connector-service/pull/723)) ([`a05e5e1`](https://github.com/juspay/connector-service/commit/a05e5e178cf133b44070d845c75f418f4666f0f0))

**Full Changelog:** [`2026.03.24.0...2026.03.25.0`](https://github.com/juspay/connector-service/compare/2026.03.24.0...2026.03.25.0)

- - -

## 2026.03.24.0

### Features

- **connector:** Add fiservcommercehub cards ([#725](https://github.com/juspay/connector-service/pull/725)) ([`c1e03e9`](https://github.com/juspay/connector-service/commit/c1e03e91275b1815abc0369ff46b871005487b69))

### Bug Fixes

- **proto:** Resolve proto consistency issues from review ([#720](https://github.com/juspay/connector-service/pull/720)) ([`bb44fb1`](https://github.com/juspay/connector-service/commit/bb44fb1ab40dfa2cfc55f606dcc764e8282b2e5b))

### Refactors

- **peachpayments:** Extract webhook body parsing to helper function and remove unused struct ([#685](https://github.com/juspay/connector-service/pull/685)) ([`4bf3703`](https://github.com/juspay/connector-service/commit/4bf37031dc0fe03cfed194d7af62a77134be6d11))

### Miscellaneous Tasks

- Folder restructure ([#756](https://github.com/juspay/connector-service/pull/756)) ([`d3a555d`](https://github.com/juspay/connector-service/commit/d3a555d57217f6119ff83e9fd05f261689572421))

**Full Changelog:** [`2026.03.23.0...2026.03.24.0`](https://github.com/juspay/connector-service/compare/2026.03.23.0...2026.03.24.0)

- - -

## 2026.03.23.0

### Features

- **connector:** Adyen network token ([#631](https://github.com/juspay/connector-service/pull/631)) ([`b706342`](https://github.com/juspay/connector-service/commit/b7063424b41b8a1aa193cf3c4094bf2119146e32))
- **framework:** Add GRACE AI to connector-service ([#718](https://github.com/juspay/connector-service/pull/718)) ([`d2a922c`](https://github.com/juspay/connector-service/commit/d2a922c02b29f058bec695517cdb6cf8d7b61d75))
- **proto:** Add payouts proto contract ([#616](https://github.com/juspay/connector-service/pull/616)) ([`dcf3aaf`](https://github.com/juspay/connector-service/commit/dcf3aafa09c22572fb14005faf597dd12e05ad9a))

### Documentation

- Restructure and improve documentation ([#728](https://github.com/juspay/connector-service/pull/728)) ([`f18221a`](https://github.com/juspay/connector-service/commit/f18221adf3c2aaf158a7718c6f4cd1d7e8302ed4))

### Miscellaneous Tasks

- **sdk-error:** Update sdk error to new proto ([#719](https://github.com/juspay/connector-service/pull/719)) ([`4984edc`](https://github.com/juspay/connector-service/commit/4984edcbdddbe62de2f2fd26220394ffb7ca5d0b))

**Full Changelog:** [`2026.03.19.0...2026.03.23.0`](https://github.com/juspay/connector-service/compare/2026.03.19.0...2026.03.23.0)

- - -

## 2026.03.19.0

### Features

- Error proto refactor ([#669](https://github.com/juspay/connector-service/pull/669)) ([`1790d55`](https://github.com/juspay/connector-service/commit/1790d5575fd1b400fb8ecf1bfaa0bfeafb33e791))

### Refactors

- **docs:** Add support for connector wise request example in multiple languages ([#637](https://github.com/juspay/connector-service/pull/637)) ([`2d66cc8`](https://github.com/juspay/connector-service/commit/2d66cc889ce9a31cd4a9b5be02510ffe90bdb93f))

### Documentation

- Restructure documentation with /docs and /docs-generated separation ([#684](https://github.com/juspay/connector-service/pull/684)) ([`d48fa46`](https://github.com/juspay/connector-service/commit/d48fa4628111cd58e93aca725acb00c4882c2929))

**Full Changelog:** [`2026.03.18.0...2026.03.19.0`](https://github.com/juspay/connector-service/compare/2026.03.18.0...2026.03.19.0)

- - -

## 2026.03.18.0

### Features

- **connector:**
  - [peachpayments] add no 3ds cards, network token payment methods ([#607](https://github.com/juspay/connector-service/pull/607)) ([`b9de702`](https://github.com/juspay/connector-service/commit/b9de702805ba45ed1accedb342362364b1aebe7a))
  - PPRO connector integration ([#568](https://github.com/juspay/connector-service/pull/568)) ([`70e4f6e`](https://github.com/juspay/connector-service/commit/70e4f6e70ad7568b9f51bf59487a3aac1b8387c9))
- **framework:** Use hyperswitch_masking from crates.io instead of git dependency ([#660](https://github.com/juspay/connector-service/pull/660)) ([`4782efa`](https://github.com/juspay/connector-service/commit/4782efa705106a827bce38d8a89d351e22ea434e))

### Miscellaneous Tasks

- Implemented Refund And RefundGet Flow For Composite Service ([#608](https://github.com/juspay/connector-service/pull/608)) ([`d0aa0a5`](https://github.com/juspay/connector-service/commit/d0aa0a55e8ea792037b500229c5d6e0ccca12d65))
- Implemented Void and Capture Flows For Composite Service ([#624](https://github.com/juspay/connector-service/pull/624)) ([`c0c71fc`](https://github.com/juspay/connector-service/commit/c0c71fc7fef7e5e661a917a8d9418b50025c7cac))

**Full Changelog:** [`2026.03.17.0...2026.03.18.0`](https://github.com/juspay/connector-service/compare/2026.03.17.0...2026.03.18.0)

- - -

## 2026.03.17.0

### Features

- **framework:** Add merchant_transaction_id in PaymentServiceGetRequest & PaymentServiceGetResponse ([#654](https://github.com/juspay/connector-service/pull/654)) ([`c43491b`](https://github.com/juspay/connector-service/commit/c43491baea60975cd2a0c5534de20ca513c9aa73))
- Http client sanity runner ([#621](https://github.com/juspay/connector-service/pull/621)) ([`6565db7`](https://github.com/juspay/connector-service/commit/6565db7363334e62252cef28480379f3e6eb10d7))

### Refactors

- **codegen:** Organize templates into per-language subdirectories ([#652](https://github.com/juspay/connector-service/pull/652)) ([`ec40f8b`](https://github.com/juspay/connector-service/commit/ec40f8bbaf45799caf86913346e2c9cd4ea7c13f))

### Miscellaneous Tasks

- **error:** Ffi error handling ([#661](https://github.com/juspay/connector-service/pull/661)) ([`985c55f`](https://github.com/juspay/connector-service/commit/985c55fad84bcfd2b109918535cb81713ba7af89))
- **uniffii:** Revert error handling ([#656](https://github.com/juspay/connector-service/pull/656)) ([`9774c5b`](https://github.com/juspay/connector-service/commit/9774c5b81eaa95214febda7bd8705bbb6d747317))

**Full Changelog:** [`2026.03.16.0...2026.03.17.0`](https://github.com/juspay/connector-service/compare/2026.03.16.0...2026.03.17.0)

- - -

## 2026.03.16.0

### Features

- **docs:** Add automated connector docs ([#625](https://github.com/juspay/connector-service/pull/625)) ([`00b9804`](https://github.com/juspay/connector-service/commit/00b98047742438f29dee827484bc069bfad4fa1d))
- **domain:** Unify ConnectorSpecificAuth → ConnectorSpecificConfig ([#627](https://github.com/juspay/connector-service/pull/627)) ([`a7a696c`](https://github.com/juspay/connector-service/commit/a7a696c3a3f546616f74a85584ab123ddf1cda15))

### Refactors

- **generate.py:** Refactor code generation to use Jinja2 templates ([#645](https://github.com/juspay/connector-service/pull/645)) ([`30cef9b`](https://github.com/juspay/connector-service/commit/30cef9baaf7acec58b0256a24386f3fc11a3048e))

### Documentation

- Add Unified Payment Protocol (UPP) specification RFC ([#646](https://github.com/juspay/connector-service/pull/646)) ([`9f140bd`](https://github.com/juspay/connector-service/commit/9f140bd54c174fce53ab4fc7374f9842e3459c1e))
- Launch blog for review ([#642](https://github.com/juspay/connector-service/pull/642)) ([`29e2fb9`](https://github.com/juspay/connector-service/commit/29e2fb9c33315bcd180c5798efce37adc528bb87))
- Update SDK javascript README ([#640](https://github.com/juspay/connector-service/pull/640)) ([`36ef23e`](https://github.com/juspay/connector-service/commit/36ef23e3369d06c8f61573875ad17bc1f1495429))
- Update API reference documentation and navigation ([#633](https://github.com/juspay/connector-service/pull/633)) ([`f57de07`](https://github.com/juspay/connector-service/commit/f57de079efd841b47afbcc725e9ed90a485c5847))

### Miscellaneous Tasks

- Scenario Based Test framework for UCS ([#580](https://github.com/juspay/connector-service/pull/580)) ([`01c4768`](https://github.com/juspay/connector-service/commit/01c4768db0ef751306ba5b0f0fa0eef24529efd9))

**Full Changelog:** [`2026.03.13.0...2026.03.16.0`](https://github.com/juspay/connector-service/compare/2026.03.13.0...2026.03.16.0)

- - -

## 2026.03.13.0

### Features

- **connector:** [Truelayer] Implement webhooks for payments and refunds ([#602](https://github.com/juspay/connector-service/pull/602)) ([`ffe6888`](https://github.com/juspay/connector-service/commit/ffe6888f6a8d339fb931188980221aa20a9e6784))

### Miscellaneous Tasks

- **error:** Add request and response error proto for ffi implementation ([#610](https://github.com/juspay/connector-service/pull/610)) ([`ac90f77`](https://github.com/juspay/connector-service/commit/ac90f773fbd450caa74a1ed2f3da145282a4fa7a))
- **remove:** Remove unused code ([#628](https://github.com/juspay/connector-service/pull/628)) ([`ee6e1b9`](https://github.com/juspay/connector-service/commit/ee6e1b9fadaef928dde3f9718a540f39283e562d))

**Full Changelog:** [`2026.03.12.0...2026.03.13.0`](https://github.com/juspay/connector-service/compare/2026.03.12.0...2026.03.13.0)

- - -

## 2026.03.12.0

### Features

- **framework:** Added all available services in app.rs ([#618](https://github.com/juspay/connector-service/pull/618)) ([`b05c372`](https://github.com/juspay/connector-service/commit/b05c37205e42d501d4bda5ebb010cfc529062879))
- **payment_methods:** Add support for Samsung Pay ([#558](https://github.com/juspay/connector-service/pull/558)) ([`e35afcc`](https://github.com/juspay/connector-service/commit/e35afccda14851fb1f6321cf9116a19398deb427))

### Refactors

- **proto:** Refactor id_type to string ([#604](https://github.com/juspay/connector-service/pull/604)) ([`3c66b11`](https://github.com/juspay/connector-service/commit/3c66b11ce7ee18bc93fc10e62b4bf295248e25b1))

**Full Changelog:** [`2026.03.11.0...2026.03.12.0`](https://github.com/juspay/connector-service/compare/2026.03.11.0...2026.03.12.0)

- - -

## 2026.03.11.0

### Features

- **connector:** [Checkout] Add l2_l3 data support in checkout ([#565](https://github.com/juspay/connector-service/pull/565)) ([`ed05bce`](https://github.com/juspay/connector-service/commit/ed05bceb35ecbbb37c50eb34af9629748bf4ade3))
- [AUTHORIZEDOTNET] ACH BankDebit ([#549](https://github.com/juspay/connector-service/pull/549)) ([`54df6fa`](https://github.com/juspay/connector-service/commit/54df6fa301550120678b10565f3b9dc9b5ffaafd))
- [FINIX] CARDS NO3DS , ACH BankDebit ([#564](https://github.com/juspay/connector-service/pull/564)) ([`6181e60`](https://github.com/juspay/connector-service/commit/6181e601d90f339c55887f70e742f9418d8ebfe2))

**Full Changelog:** [`2026.03.10.0...2026.03.11.0`](https://github.com/juspay/connector-service/compare/2026.03.10.0...2026.03.11.0)

- - -

## 2026.03.10.0

### Features

- **payment_methods:** Add ACH (eCheck) support to Forte connector ([#576](https://github.com/juspay/connector-service/pull/576)) ([`d696886`](https://github.com/juspay/connector-service/commit/d696886a6db355c631d49069a3f0c0fbfa353d5b))
- **proto:** Change the proto package name ([#603](https://github.com/juspay/connector-service/pull/603)) ([`19101f3`](https://github.com/juspay/connector-service/commit/19101f3bf2900dd6f1953db48cb26900051ef8ac))
- Proto changes for sdk configs overridable vs non overridable ([#589](https://github.com/juspay/connector-service/pull/589)) ([`017e0e3`](https://github.com/juspay/connector-service/commit/017e0e3601cb68215c9a371c411486e9b21c0b5a))

### Refactors

- Simplify header handling by making them optional and inferring connector from `x-connector-auth` header ([#590](https://github.com/juspay/connector-service/pull/590)) ([`6fd2e37`](https://github.com/juspay/connector-service/commit/6fd2e37f51f1f6fa149270c1c667560b88c46aaa))

### Miscellaneous Tasks

- Added Composite Get Flow ([#575](https://github.com/juspay/connector-service/pull/575)) ([`1179bb7`](https://github.com/juspay/connector-service/commit/1179bb78718adf692df1c465cea02c9e40e01d65))

**Full Changelog:** [`2026.03.09.0...2026.03.10.0`](https://github.com/juspay/connector-service/compare/2026.03.09.0...2026.03.10.0)

- - -

## 2026.03.09.0

### Bug Fixes

- **clippy:** Fix clippy error ([#596](https://github.com/juspay/connector-service/pull/596)) ([`eb197f7`](https://github.com/juspay/connector-service/commit/eb197f7e187315dcbe3a0e86749660eb99a952e4))

### Refactors

- **client:** Per-service SDK clients from services.proto boundaries ([#595](https://github.com/juspay/connector-service/pull/595)) ([`911373a`](https://github.com/juspay/connector-service/commit/911373a896eebc787a8c2b592863c1e46be58d34))

**Full Changelog:** [`2026.03.06.0...2026.03.09.0`](https://github.com/juspay/connector-service/compare/2026.03.06.0...2026.03.09.0)

- - -

## 2026.03.06.0

### Features

- Ach bankdebit integration for checkout ([#547](https://github.com/juspay/connector-service/pull/547)) ([`4ba9117`](https://github.com/juspay/connector-service/commit/4ba9117fcbb6d2bcde93fcb2eff6588960f98808))
- Ach bankdebit integration for jpmorgan ([#553](https://github.com/juspay/connector-service/pull/553)) ([`61aec3b`](https://github.com/juspay/connector-service/commit/61aec3bf5f2e76aeefe2f5cad930601acb88d533))
- Helper for multi form data as bytes to support with ffi lang ag… ([#566](https://github.com/juspay/connector-service/pull/566)) ([`d44785e`](https://github.com/juspay/connector-service/commit/d44785e87fbdc0b6e8ea66b3dadf3944865fc557))
- FFI implementation ([#515](https://github.com/juspay/connector-service/pull/515)) ([`00e5edf`](https://github.com/juspay/connector-service/commit/00e5edf0369cb6007010b23fb26bc43dda1adf8f))
- [PAYSAFE] ACH BankDebit ([#556](https://github.com/juspay/connector-service/pull/556)) ([`f9300f3`](https://github.com/juspay/connector-service/commit/f9300f3d040c78aee5d793ec10a56bc68325120b))

### Bug Fixes

- Redirect response removed ([#514](https://github.com/juspay/connector-service/pull/514)) ([`b275d05`](https://github.com/juspay/connector-service/commit/b275d05066690e080e5dfb658ccf567e9d3aea24))

**Full Changelog:** [`2026.03.04.0...2026.03.06.0`](https://github.com/juspay/connector-service/compare/2026.03.04.0...2026.03.06.0)

- - -

## 2026.03.03.0

### Features

- **connector:** [Revolut] Rename RevolutAuth "api_key" field and add "signing_secret" for webhook source verification ([#570](https://github.com/juspay/connector-service/pull/570)) ([`6bc06bd`](https://github.com/juspay/connector-service/commit/6bc06bdc3f5f332d605a5541dc3e57bce20903a6))

**Full Changelog:** [`2026.03.02.0...2026.03.03.0`](https://github.com/juspay/connector-service/compare/2026.03.02.0...2026.03.03.0)

- - -

## 2026.03.02.0

### Features

- **connector:** [revolv3] add recurring support for non-3ds card payments ([#554](https://github.com/juspay/connector-service/pull/554)) ([`6a85fd4`](https://github.com/juspay/connector-service/commit/6a85fd47eeaacc6fa40fd38c91930c373eb7a476))
- Webhook support for paypal ([#440](https://github.com/juspay/connector-service/pull/440)) ([`7e9496f`](https://github.com/juspay/connector-service/commit/7e9496f2b0d261c0092241efc8875d23b4e6161d))
- [NOVALNET] ACH BankDebit ([#563](https://github.com/juspay/connector-service/pull/563)) ([`c4f52ae`](https://github.com/juspay/connector-service/commit/c4f52ae0a89ba63a87efca7b3cdd53413da1647a))
- Typed ConnectorSpecificAuth with header-based auth resolution via X-Connector-Auth ([#555](https://github.com/juspay/connector-service/pull/555)) ([`23fb46a`](https://github.com/juspay/connector-service/commit/23fb46a5c6e36b3454124b413e6db585ebcd0cac))

### Miscellaneous Tasks

- **connector:** Add warning comment about dtd validation to redsys soap api ([#560](https://github.com/juspay/connector-service/pull/560)) ([`a941b53`](https://github.com/juspay/connector-service/commit/a941b531eacc40684ed8800a93c373f84201f20e))

**Full Changelog:** [`2026.02.26.0...2026.03.02.0`](https://github.com/juspay/connector-service/compare/2026.02.26.0...2026.03.02.0)

- - -

## 2026.02.26.0

### Features

- **connector:** [revolv3] add no-threeds card payments ([#520](https://github.com/juspay/connector-service/pull/520)) ([`4cf7158`](https://github.com/juspay/connector-service/commit/4cf7158a744fc77bf23765a0c00951059197cb8a))
- **core:** Added Missing BankTransfer, BankDebit & BankRedirect Payment Method Types ([#538](https://github.com/juspay/connector-service/pull/538)) ([`84493fe`](https://github.com/juspay/connector-service/commit/84493fefd9acfa016d380683a7a8c5e2e32d6b1f))
- [STAX] ACH BankDebit ([#548](https://github.com/juspay/connector-service/pull/548)) ([`50bf11c`](https://github.com/juspay/connector-service/commit/50bf11c04e0158e6e0b425b22d0695df380b9522))

### Miscellaneous Tasks

- Added Composite Authorize Flow ([#517](https://github.com/juspay/connector-service/pull/517)) ([`fedc4ad`](https://github.com/juspay/connector-service/commit/fedc4ad617862addc81c08016635380031accf12))

**Full Changelog:** [`2026.02.25.0...2026.02.26.0`](https://github.com/juspay/connector-service/compare/2026.02.25.0...2026.02.26.0)

- - -

## 2026.02.25.0

### Features

- **connector:** [Checkout] Implement googlepay and applepay decrypt flow and card ntid flow ([#546](https://github.com/juspay/connector-service/pull/546)) ([`576dfbe`](https://github.com/juspay/connector-service/commit/576dfbe4c3e3113a30d607c84d1bdcd43e26412b))
- Ach bankdebit integration for nmi ([#545](https://github.com/juspay/connector-service/pull/545)) ([`e07b1c3`](https://github.com/juspay/connector-service/commit/e07b1c3b71d02396fc6c8284dddee8958b8e3e40))

### Miscellaneous Tasks

- Refactored the wallet Payment Method ([#526](https://github.com/juspay/connector-service/pull/526)) ([`bb898de`](https://github.com/juspay/connector-service/commit/bb898deefab57b6100ca07754c1427a8035cfe50))

**Full Changelog:** [`2026.02.24.0...2026.02.25.0`](https://github.com/juspay/connector-service/compare/2026.02.24.0...2026.02.25.0)

- - -

## 2026.02.24.0

### Features

- **connector:** Adyen voucher paymentmethod added ([#500](https://github.com/juspay/connector-service/pull/500)) ([`948bd45`](https://github.com/juspay/connector-service/commit/948bd45c0a5ba816a25f2793265c2469609f4e69))

**Full Changelog:** [`2026.02.23.0...2026.02.24.0`](https://github.com/juspay/connector-service/compare/2026.02.23.0...2026.02.24.0)

- - -

## 2026.02.23.0

### Features

- **connector:** [trustpay] introduce wallet support - apple pay and google pay ([#503](https://github.com/juspay/connector-service/pull/503)) ([`5976300`](https://github.com/juspay/connector-service/commit/5976300a6eb3746990502970ca089b4eac4b4e24))

**Full Changelog:** [`2026.02.20.0...2026.02.23.0`](https://github.com/juspay/connector-service/compare/2026.02.20.0...2026.02.23.0)

- - -



### Bug Fixes

- Add protoc installation in ci

- Fmt

- Clippy and spell checks 

- Run ci checks in merge queue 

- **core:** Fixed the rust client library and its usage 

- **connector:** [ADYEN] Fix Error Response Status 

- **config:** Add list parse key for proxy.bypass_proxy_urls environment variable 

- Proto fixes (Add Implementations for RefundService and DisputeService) 

- Revoked the ability of child to mutate payment flow data 

- Order_id is made optional 

- Changing default return status type to authorizing 

- Removed the default non deterministic fallback from amount converter 

- Status code not optional 

- Razorpay error status fix 

- Paytm naming 

- **connector-integration:** Update expand_fn_handle_response macro with preprocess_response logic 

- Sanitize the branch name with Slash for image tag creation 

- **connector:** Fix authorizedotnet payment flows with adding preprocess response bytes method 

- Raw connector response changes 

- Initialize Kafka metrics at startup and resolve Clippy warnings in common-util crate 

- Convert _DOT_ to . for audit event nested keys ENV parsing 

- Convert _DOT_ to . for audit event nested keys ENV parsing for transformation and extraction 

- Added masked_serialize for audit events 

- Razorpay reference id 

- Initializing event publisher only if config.event is enabled 

- Improve flow mapping and make audit events fail-safe 

- Capture method optional handling 

- Customer_id for authorizedotnet 

- Email consumption from payment method billing in Razorpay 

- Docker public repo fix 

- **configs:** Add Bluecode's base url in sandbox and production configs 

- **cybersource:** Use minor_refund_amount instead of minor_payment_amount in refund transformer 

- Resolve disparity in Authorizedotnet flows (Authorize, RepeatPayment, SetupMandate) 

- **Access_token_flow:** Added proto field to accept expires_in_seconds in request 

- **cybersource:** Use security_code and state_code in authorize flow 

- **audit:** Ensure grpc audit events emit even for early request parsing failures 

- Authentication flow request and response handling fix 

- Fixed xendit tests for pending cases 

- Noon expiry year and fiuu three ds 

- **stripe:** Update error handling to use message instead of code for response errors 

- **noon:** Update error response message handling to use the correct message field 

- **cybersource:** Update error handling to use message instead of reason 

- Add optional error_reason field to payment responses 

- Diff fixes for Novalnet Authorize flow 

- **noon:** Refund diff check for connector noon 

- **razorpay:** Change payment_capture field type from boolean to integer 

- Capture body changes and baseurl changes 

- Adyen Diff Check Resolve 

- **Braintree:** Refund diff check for connector Braintree 

- Mapping wrongly done for hipay in types.rs 

- Stripe connector_response diff fix 

- Change address type for Customer Create and PaymenMethodToken Create Request 

- Sandbox url fix 

- [WORLDPAYVANTIV] sandbox url fix 

- **Trustpay:** AccessToken creation fix 

- **Rapyd:** Authorize diff check fix 

- Merchant_reference_payment_id proto change 

- Removed git from dockerignore to add build versions in health check 

- **Fiserv:** Authorize, Capture, Void, Refund diff check for connector Fiserv 

- Reverting merchant_reference_payment_id field addition 

- Populate payment method token for AuthorizeOnly request 

- Fix Customer_Acceptance conversion from proto to connector_type 

- Diff correction for multisafepay 

- **bluesnap:** Address `merchantTransactionId` being `IRRELEVANT_ATTEMPT_ID` instead of actual `attempt_id` 

- Adyen prod diff check parity 

- Diff checker changes in hipay 

- Fixed metadata to accept all values in Authorize flow 

- Checkout Diff check fixes 

- Removed extra ; in payments.proto file 

- **connector:** [paysafe] make payment method token calls work for authorizeonly flow 

- Status handling to use router_data.status during error case 2xx 

- Diff check fixes for Xendit Authorize flow 

- Adyen brand name lower case to match hyperswitch diff 

- **connector:** [bluesnap] pass `connector_request_ref_id` instead of `payment_id` 

- **connector:** Fiserv RSync flow Diff fix 

- Correct mapping of metadata 

- Capture, Void, Refund Request 

- Removed the authorization_indicator_type field from Authdotnet Req 

- **connector:** Paypal Capture & Void flow 

- [WORLPAYVANTIV] Diff Checks 

- Diff check fixes for Dlocal 

- Adyen url on non test mode for authorize,void,etc 

- Remove the parallel execution of test in Run test 

- Remove unused field 

- Added Capture Method in Cybersource Repeat Payment Response 

- CavvAlgorithm in proto missing field 

- Resolved RouterData diffs in Prod for Authorizedotnet  

- **connector:** Fix Razorpay metadata to accept all values 

- RepeatPayment Merchant configured Currency Handling 

- Adyen shoppername to none for bankredirect, repeatpayment 

- RouterData diff fix for Novalnet & Cashtocode 

- RouterData diff fix for Fiuu PSync 

- Add secondary base url for Fiuu 

- Diff fix for adyen and paypal repeat payments 

- [CYBERSOURCE] PSYNC DIFF FIX 

- Trustpay refund fix 

- Paypal missing redirect_uri logic in form_fields for 3DS flow 

- **payload:** Do not pass `content-type` header in sync calls 

- **connector:** Map `Ds_State` to status in Redsys PSync when `Ds_Response` is absent 

- **connector:** Rapyd amount type in request 

- Adyen webhook fix 

- Added missing proto to domain conversion of merchant_account_metadata for setupmandate 

- **connector:** [NOVALNET] Populating connector transaction id during 2xx failures 

- **connector:** Request diff fix for Stripe & Cybersource 

- **connector:** [NEXIXPAY] DIFF FIX 

- **connector:** [Fiuu] Fixed payment status being sent as Pending for Fiuu when the connector response is FiuuPaymentsResponse::Error 

- Handled metadata Parsing Err Gracefully in Core 

- Revert "Handled metadata Parsing Err Gracefully in Core" 

- PAYPAL Authorize 2xx error handling and connector_metadata diff in psync 

- **payment_method:** Blik and sofort bank redirect payment method type defaulting to card 

- **connector:** Paypal Router Data Fix in Authorize and RepeatPayment Flow 

- Populate connector response for Repeat Everything Flow's Err response 

- **connector:** Mifinity 5xx Error Handling 

- **connector:** Fixed Volt Default Response and PSync Response Handling 

- **connector:** Noon RSync Url & Default Status 

- Incremental_authorization_allowed and cybersource repeatpayment diff fix 

- **redsys:** Correct XML element ordering in SOAP sync requests to comply with DTD validation 

- Add dev tools via nix

- Standardize setup instructions to use 'make run' in SDK makefiles and READMEs

- Addressing comments of pr #515 

- Install libpq for macOS builds

- Make SDK Makefiles work from any directory


### Documentation

- Add memory banks for folder on interests 

- **setup.md:** Add setup instructions for local development setup 

- **setup.md:** Toml always prod.toml issue fix for docker 

- Remove example directory references from SDK READMEs


### Features

- **core:** Added macros and Adyen authorize with macros 

- **core:** Add Setup Mandate Flow 

- **core:** Added accept dispute (L2) and accept dispute for Adyen (L3) 

- **core:** Added Submit evidence (L2) and Submit evidence for Adyen (L3) 

- **core:** Implement Error Framework 

- **connector:** Added macros for adyen flows 

- Add macro implementations for granular apis in L2 layer 

- **docs:** Connector Integration With Macros Guide Doc 

- **core:** Added Defend Dispute flow (L2) and Adyen Defend Dispute(L3) 

- **core:** Added Dispute Webhooks flow (L2) and Dispute Webhooks for Adyen (L3) 

- **core:** [ADYEN, RAZORPAY] Added util functions for Connector Specifications & Validations 

- **core:** Added Google Pay and Apple Pay Wallets(L2) and Adyen (L3) flow 

- Add all_keys_required and raw_connector_response 

- **core:** Added response preprocessing in macros 

- **connector:** Added cards flow and unit tests for Fiserv 

- **connector:** Added cards flow and unit tests for elavon 

- **core:** Downgrade Resolver to Fix compatibility with Hyperswitch 

- **connector:** Added cards flow and unit tests for Xendit 

- Add HTTP health endpoint for Kubernetes probes 

- **connector:** Added Authorization flow and tests for checkout 

- Add structured logs 

- Adding integrity framework support 

- Added Metrics to the UCS 

- Adding source verification framework 

- **connector:** Added cards flow and unit tests for Authorizedotnet 

- Razorpay integration v2/v1 

- Phonepe UPI integration 

- Cashfree upi integration 

- **connector:** Added cards flow and tests for Fiuu 

- **connector:** [PAYU] Payu Connector Integration 

- Network status being passed 

- **connector:** Added authorize flow and tests for Cashtocode and Reward PaymentMethod 

- Headers Passing 

- **connector:** Added cards flow and tests for Novalnet 

- **config:** Add Coderabbit Configuration 

- Add new trait for payment method data type  

- **connector:** [NEXINETS] Connector Integration 

- Patym upi integration 

- **connector:** [NOON] Connector Integration 

- Add audit logging and direct Kafka logging with tracing-kafka 

- **connector:** [PAYU] Payu PSync flow 

- Adding sync for phone pe 

- **connector:** [MIFINITY] Connector Integration 

- **core:** Implemented CardNumber type in proto 

- **core:** Added Secret String Type in Proto 

- **core:** Renamed cards, common_enums and common_utils crate 

- **config:** Updated Coderabbit Guidelines 

- **connector:** Added wallet payments support for Novalnet 

- **core:** Added Masked Serialize for Golden Log Lines and Added SecretString type to Emails and Phone Number in Proto 

- **core:** Setup G2H to use compile_protos_with_config() function 

- Implement lineage ID tracking for distributed request tracing 

- **core:** Added SecretString type for first_name and last_name 

- **core:** Injector crate addition 

- **connector:** [BRAINTREE] Connector Integration and PaymentMethodToken flow 

- Setup automated nightly release workflows 

- **core:** Access token flow 

- **connector:** [VOLT] Connector Integration  

- **connector:** [BLUECODE] Added Bluecode Wallet in UCS 

- Introduce production/sandbox configs 

- **core:** Implement two step payment webhooks processing 

- **connector:** Added authorize, psync and tests for Cryptopay and CryptoCurrency PaymentMethod 

- Added raw_connector_request in ucs response 

- Emit event for grpc request and refactor event publisher to synchronous 

- **connector:** [HELCIM] Connector Integration  

- **core:** PreAuthenticate, Authenticate and PostAuthenticate flow 

- **connector:** [Dlocal] Connector Integration 

- **connector:** [Placetopay] Connector Integration 

- Emitting lineage id an reference id to kafka metadata in events 

- **connector:** [Rapyd] Connector Integration 

- **framework:** Run UCS in Shadow mode  

- **connector:** [Aci] Connector Integration 

- **connector:** [TRUSTPAY] Connector Integration PSync flow 

- **connector:** Added AccessToken flow for trustpay 

- **connector:** Added cards flow and tests for Stripe 

- **core:** Added SecretString type for raw_connector_request and raw_connector_response 

- **connector:** [CYBERSOURCE] Connector Integration 

- **core:** Added Create connector customer flow 

- Adding_new_field_for_Merchant_account_metadata 

- **connector:** Diff check fixes for Stripe, Cybersource & Novalnet 

- **connector:** [Worldpay] Connector Integration  

- **connector:** [Worldpayvantiv] Connector Integration and VoidPostCapture flow implemented 

- **connector:** Added SetupMandate, RepeatPayment and CreateConnectorCustomer flows for stripe 

- **connector:** Added RepeatPayment flow for cybersource 

- **connector:** [payload] implement core flows, card payment method and webhooks 

- Unmask x-shadow-mode header in logs 

- **connector:** [FISERVEMEA] Connector Integration  

- Add test mode and mock PG API integration 

- **connector:** [DATATRANS] Connector Integration  

- **connector:** [AUTHIPAY] Connector Integration 

- **connector:** Added Refund flow for Authorizedotnet 

- Add wait screen information for UPI payments 

- **connector:** [SILVERFLOW] Connector Integration  

- **connector:** [CELEROCOMMERCE] Connector Integration 

- Introduce session token create grpc function 

- Introduce access token create grpc function 

- **connector:** [Paypal] Connector Integration 

- **connector:** [STAX] Connector Integration 

- **connector:** [Stripe] Add Apple pay, Google pay & PaymentMethodtoken flow for Stripe 

- Introduce payment authorize only create grpc function 

- Client creation based on proxy 

- **trustpay:** Implement error type mapping and enhance error handling 

- Introduce connector customer create grpc function 

- Encoded data in psync separate field 

- Introduce create order grpc function 

- **connector:** [MULTISAFEPAY] Connector Integration 

- Introduce create payment method token create grpc function 

- Introduce register only grpc function 

- **connector:** [HIPAY] Connector Integration  

- **connector:** [TRUSTPAYMENTS] Connector Integration 

- **connector:** [GLOBALPAY] Connector Integration 

- **connector:** Add bluesnap -- no3ds authorize, void, capture, refund, psync, rsync and webhooks 

- **connector:** [paysafe] integrate no3ds card, refund, void, capture 

- Added Config Overrides 

- **connector:** Billwerk Connector Integration 

- **connector:** [NMI] Connector Integration 

- Enhance gRPC payment requests with order_id, payment_method_token, and access_token support 

- **connector:** Add Forte Connector 

- **connector:** [SHIFT4] Connector Integration 

- **connector:** Added bamboraapac integration 

- **connector:** [IATAPAY] Connector Integration 

- **connector:** [NEXIXPAY] Connector Integration 

- **core:** Added SdkSessionToken Flow support 

- **connector:** [NUVEI] Connector Integration  

- GooglePayThirdPartySdk, ApplePayThirdPartySdk, PaypalSdk wallet support for braintree 

- **connector:** Introduce barclaycard  

- Paypal refund rsync flow 

- **connector:** [AIRWALLEX] Connector Integration 

- **framework:** Implemented Custom HTTP Integration Layer 

- **connector:** Trustpay Refund & RSync flow 

- **connector:** Bankofamerica Connector Integration 

- **connector:** [Powertranz] Connector Integration  

- Paypal Threeds flow Added 

- **connector:** Nexinets void flow & PSync, Capture, Refund, RSyns diff check fix 

- Setupmandate and repeat payment flow for paypal 

- **connector:** [BAMBORA] Connector Integration 

- Enable clippy for connector integration crate 

- **connector:** [Checkout] Added Setupmandate & Repeatpayment flows for Checkout 

- **connector:** [PAYME] Connector Integration 

- **connector:** [TSYS] Connector Integration 

- **connector:** Refactored Volt connector and Refund & RSync flow implementation 

- **connector:** [WORLDPAYXML] Connector Integration 

- **connector:** [Stripe] Add Banktransfer, BNPL, BankRedirect PMs for stripe 

- **connector:** [SHIFT4] Bank-Redirect 

- **connector:** Jpmorgan 

- **connector:** Revolut Connector Integration  

- **connector:** Revolut pay fix 

- Added upi_source for cc/cl 

- **core:** Add support for NetworkTokenWithNTI and NetworkMandateId in RepeatPayment 

- **connector:** [AIRWALLEX] Bank-Redirect 

- **connector:** [GLOBALPAY] Bank-Redirect 

- **connector:** Refactor Calida 

- **core:** Add connector_order_reference_id for Psync 

- **connector:** [PAYPAL] Bank-Redirect 

- **connector:** Trustpay Bank Transfer & Bank Redirect Payment Method 

- Adyen bankredirect payment method 

- **connector:** [PAYBOX] Connector Integration 

- **connector:** [LOONIO] Connector Integration  

- **connector:** Braintree RepeatPayment Flow 

- **connector:** [GIGADAT] Connector Integration 

- Repeatpayment, nti flow for adyen 

- Add granular Claude rules for connector integration 

- **framework:** Added IncrementalAuthorization Flow support 

- **core:** MandateRevoke flow 

- Added  Network-level error details in proto 

- **connector:** [Fiuu] Added RepeatPayment flow 

- **connector:** [GETNETGLOBAL] Connector Integration  

- **core:** Changed Metadata Type to SecretString 

- **wellsfargo:** Connector integration 

- **connector:** Refactored Cybersource Mandate Payments 

- **connector:** [Adyen] Implement Bank debits  

- Add bank transfer support in adyen 

- **connector:** [NovalNet] Implement Bank Debits 

- **connector:** [ADYEN] card redirect Integration  

- **connector:** Braintree Card 3DS PaymentMethod 

- **connector:** [MOLLIE] Connector Integration 

- Disable gzip decompression in test mode 

- Noon repeateverything flow implementation 

- **framework:** Added redirection_data field in PSync response and test_mode field in PSync request 

- **connector:** [Hyperpg] Integrate Card flows 

- **connector:** Phonepe upi cc/cl response handling 

- Adyen gift card 

- **connector:** Razorpay - added pay mode handling in upi sync response  

- **framework:** Added VerifyRedirectResponse flow 

- **connector:** Implement incoming webhooks for trustpay 

- **framework:** Added missing CardNetwork Types 

- **connector:** Zift Connector Integration 

- **payment_method_data:** [adyen] Auth code in payment response 

- **connector:** Gigadat Macro Implementation 

- **framework:** Introduce BodyDecoding trait 

- **connector:** Added Adyen paylater paymentmethod 

- Uniffi working implementation for JS/Java/Python 

- **framework:** Changed access_token type from String to SecretString in proto and connector_types 

- **connector:** Added ConnectorResponse for Connector Loonio 

- Add flake.lock

- **ci:** Set up GitHub release workflow with multi-platform builds 

- Enable release workflow on branches

- **connector:** [trustpay] introduce wallet support - apple pay and google pay 

- Make examples work across directories


### Miscellaneous Tasks

- Address Rust 1.88.0 clippy lints 

- Wrapper for log 

- Log sanity (Updated code) 

- Added setupmandate flow to authorizedotnet 

- Added support for raw connector response for Authorizedotnet 

- Status of SetupMandate changed from authorize to charged 

- Added webhooks support in cashtocode 

- Added amount converter 

- Added webhooks support in Novalnet 

- **core:** Removing debug logging which is set manually 

- **version:** 2025.09.17.0

- Add amount conversion wrapper and integrity checks for Xendit 

- Update git tag for hyperswitch repo 

- **version:** 2025.09.18.0

- **version:** 2025.09.19.0

- **version:** 2025.09.22.0

- Added webhooks support in Fiuu 

- **version:** 2025.09.23.0

- **version:** 2025.09.24.0

- **version:** 2025.09.25.0

- Added OnlineBankingFpx, DuitNow payment methods support 

- **version:** 2025.09.25.1

- **version:** 2025.09.26.0

- Update git tag for hyperswitch repo 

- **version:** 2025.09.29.0

- **version:** 2025.09.30.0

- **version:** 2025.10.01.0

- **version:** 2025.10.02.0

- **version:** 2025.10.08.0

- Added webhooks support in Noon 

- **version:** 2025.10.09.0

- **version:** 2025.10.10.0

- **version:** 2025.10.10.1

- **version:** 2025.10.14.0

- Added webhooks support in Cryptopay 

- **version:** 2025.10.16.0

- **version:** 2025.10.17.0

- **version:** 2025.10.23.0

- **version:** 2025.10.27.0

- **version:** 2025.10.28.0

- **version:** 2025.10.29.0

- **version:** 2025.10.30.0

- **version:** 2025.10.31.0

- **version:** 2025.11.04.0

- **version:** 2025.11.04.1

- **version:** 2025.11.05.0

- **version:** 2025.11.10.0

- **version:** 2025.11.11.0

- **version:** 2025.11.12.0

- **version:** 2025.11.13.0

- Fixed Void and Capture flow as per diff checker 

- **version:** 2025.11.14.0

- **version:** 2025.11.17.0

- **version:** 2025.11.17.1

- **version:** 2025.11.18.0

- **version:** 2025.11.19.0

- **version:** 2025.11.19.1

- Added dynamic content type selection and authorize flow for Trustpay 

- **version:** 2025.11.19.2

- **version:** 2025.11.21.0

- **version:** 2025.11.24.0

- **version:** 2025.11.25.0

- **core:** Updating tokio and hyperswitch dependency 

- **version:** 2025.11.25.1

- **version:** 2025.11.26.0

- **version:** 2025.11.27.0

- **version:** 2025.11.28.0

- **version:** 2025.12.01.0

- **version:** 2025.12.02.0

- **version:** 2025.12.03.0

- Add trigger to push image to ghcr when tag is created 

- **version:** 2025.12.03.1

- **version:** 2025.12.04.0

- **version:** 2025.12.05.0

- **version:** 2025.12.08.0

- **version:** 2025.12.09.0

- **version:** 2025.12.10.0

- **version:** 2025.12.10.1

- **version:** 2025.12.11.0

- **version:** 2025.12.11.1

- **version:** 2025.12.12.0

- **version:** 2025.12.15.0

- **version:** 2025.12.16.0

- **version:** 2025.12.17.0

- **version:** 2025.12.18.0

- **version:** 2025.12.19.0

- **version:** 2025.12.23.0

- **version:** 2025.12.24.0

- **version:** 2025.12.25.0

- **version:** 2025.12.30.0

- **version:** 2025.12.31.0

- **version:** 2026.01.01.0

- **version:** 2026.01.05.0

- **version:** 2026.01.08.0

- **version:** 2026.01.09.0

- **version:** 2026.01.12.0

- **version:** 2026.01.12.1

- **version:** 2026.01.13.0

- **version:** 2026.01.13.1

- **version:** 2026.01.13.2

- **version:** 2026.01.14.0

- **version:** 2026.01.14.1

- **version:** 2026.01.15.0

- **version:** 2026.01.19.0

- **version:** 2026.01.21.0

- Proto code owners 

- **version:** 2026.01.22.0

- **version:** 2026.01.23.0

- **version:** 2026.01.26.0

- **version:** 2026.01.27.0

- **version:** 2026.01.28.0

- Populate connector response field in error response 

- **version:** 2026.01.29.0

- **version:** 2026.01.30.0

- **version:** 2026.02.02.0

- **version:** 2026.02.03.0

- [Auth.net] Response field made optional 

- **version:** 2026.02.04.0

- **version:** 2026.02.05.0

- Updated the creds file 

- **version:** 2026.02.06.0

- **version:** 2026.02.06.1

- Added Resource ID, Service Name, and Service Type for UCS Events 

- **version:** 2026.02.10.0

- Adding failure status to customer create response 

- **version:** 2026.02.11.0

- **version:** 2026.02.11.1

- **version:** 2026.02.12.0

- **version:** 2026.02.13.0

- **version:** 2026.02.13.1

- **version:** 2026.02.16.0

- Directory organization/naming

- Added Crate for Composite Flows 

- **version:** 2026.02.18.0

- **version:** 2026.02.18.1

- **version:** 2026.02.20.0

- Disable strict conventional commits requirement

- Use right toolchain action

- Use right toolchain action

- Use right toolchain action

- **fmt:** Run formatter

- Add protoc setup and use cargo build for native Linux

- Remove obsolete ci-makefiles directory


### Performance

- Optimize release workflow with parallel SDK packaging and caching


### Refactor

- **proto:** Improve consistency and conventions in payment.proto 

- Removing hyperswitch dependency 

- Adding getter function for domain types and adding some util functions 

- Remove unnecessary qualifications in interfaces crate 

- **connector:** [RAZORPAY] populate error for success response in sync 

- Added Webhook Events 

- Added proper referer handling 

- **connector:** [PHONEPE] refactor phonepe and add UPI_QR support 

- **connector:** Update phonepe sandbox endpoint 

- **connector:** [RAZORPAY] update Razorpay connector diffs 

- Use typed connector response with masking for events 

- **connector:** [PHONEPE] refactor status mapping 

- **connector:** [PAYTM] refactor UPI flows for Paytm 

- Flattened the payment method in proto 

- Use namespace imports for connectors in types.rs 

- Made mandatory fields in authorize flow optional 

- Refactor config override functionality 

- **connector:** Add url safe base64 decoding support 

- Use proper error mapping instead of hardcoded connector_errors for Authorize 

- **connector:** [redsys] skip serializing fields that are `none` and sort fields in alphabetical order 

- Event publisher to log processed event even when publisher is disabled 

- **connector:** [PHONEPE] add Phonepe specific headers and target_app for upi request 

- Rename x86 targets to x86_64 and limit to native platforms

- Consolidate SDK build and packaging into sdk/ directory

<!-- generated by git-cliff -->
