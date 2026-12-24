// AUTO-GENERATED — do not edit by hand.
// Source: services.proto  |  Regenerate: make generate  (or: python3 scripts/generators/code/generate.py --lang javascript)

import koffi from "koffi";
import path from "path";
// @ts-ignore - generated CommonJS module
import { types } from "./generated/proto.js";

// Standard Node.js __dirname
declare const __dirname: string;
const _dirname = __dirname;

// ── Config ────────────────────────────────────────────────────────────────────

/**
 * Connection configuration for the gRPC client.
 * Field names must be snake_case — they are serialised to JSON and sent to the
 * Rust FFI layer which deserialises them into GrpcConfigInput.
 * 
 * The connector_config field should contain the connector-specific authentication
 * and configuration in the format expected by the server:
 * {"config": {"ConnectorName": {"api_key": "...", ...}}}
 */
export interface GrpcConfig {
  endpoint: string;
  connector: string;
  connector_config: Record<string, unknown>;
}

// ── koffi FFI bindings ────────────────────────────────────────────────────────

interface GrpcFfi {
  call: (
    method:    string,
    configPtr: Buffer,
    configLen: number,
    reqPtr:    Buffer,
    reqLen:    number,
    outLen:    number[],
  ) => unknown;
  free: (ptr: unknown, len: number) => void;
}

function loadGrpcFfi(libPath?: string): GrpcFfi {
  if (!libPath) {
    const ext = process.platform === "darwin" ? "dylib" : "so";
    libPath = path.join(_dirname, "generated", `libhyperswitch_grpc_ffi.${ext}`);
  }

  const lib = koffi.load(libPath);

  const call = lib.func("hyperswitch_grpc_call",
    koffi.pointer("uint8"),
    [
      "str",
      koffi.pointer("uint8"),
      "uint32",
      koffi.pointer("uint8"),
      "uint32",
      koffi.out(koffi.pointer("uint32")),
    ],
  );

  const free = lib.func("hyperswitch_grpc_free", "void", [
    koffi.pointer("uint8"),
    "uint32",
  ]);

  return { call, free };
}

// ── SecretString field normalization ─────────────────────────────────────────

const _SECRET_STRING_FIELDS: Record<string, readonly string[]> = {
  TokenPaymentMethodType: ["token"],
  CardDetailsWithNoCvc: ["cardNumber", "cardExpMonth", "cardExpYear", "cardHolderName"],
  CardDetails: ["cardNumber", "cardExpMonth", "cardExpYear", "cardCvc", "cardHolderName"],
  ProxyCardDetails: ["cardNumber", "cardExpMonth", "cardExpYear", "cardCvc", "cardHolderName"],
  WalletProxyApplePayDetails: ["applicationPrimaryAccountNumber", "applicationExpirationMonth", "applicationExpirationYear", "onlinePaymentCryptogram", "eciIndicator", "deviceManufacturerIdentifier"],
  WalletProxyGooglePayDetails: ["applicationPrimaryAccountNumber", "cardExpMonth", "cardExpYear", "cryptogram", "eciIndicator", "authMethod"],
  ApplePayDecryptedData: ["applicationPrimaryAccountNumber", "applicationExpirationMonth", "applicationExpirationYear", "deviceManufacturerIdentifier"],
  ApplePayCryptogramData: ["onlinePaymentCryptogram"],
  GooglePayDecryptedData: ["cardExpMonth", "cardExpYear", "applicationPrimaryAccountNumber", "cryptogram"],
  PaymentCredential: ["dpanLastFourDigits", "cardLastFourDigits"],
  TokenData: ["data"],
  QwikcilverDirectWallet: ["walletNumber"],
  PazeWallet: ["completeResponse"],
  PazeToken: ["paymentToken", "tokenExpirationMonth", "tokenExpirationYear", "paymentAccountReference"],
  PazeDynamicData: ["dynamicDataValue"],
  PazePhoneNumber: ["countryCode", "phoneNumber"],
  PazeConsumer: ["firstName", "lastName", "fullName", "emailAddress"],
  PazeAddress: ["name", "line1", "line2", "line3", "city", "state", "zip"],
  PazeDecryptedData: ["clientId"],
  MifinityRedirectWallet: ["dateOfBirth"],
  PaypalRedirectWallet: ["email"],
  ApplePayThirdPartySdkWallet: ["token"],
  GooglePayThirdPartySdkWallet: ["token"],
  PaypalSdkWallet: ["token"],
  UpiCollect: ["vpaId"],
  PixPayment: ["pixKey", "cpf", "cnpj"],
  OnlineBankingFinland: ["email"],
  OpenBanking: ["iban", "accountNumber", "sortCode", "accountHolderName", "additionalDetails"],
  Trustly: ["accountHolderName", "additionalDetails", "bankLastDigits", "connectorInstrumentId"],
  Giropay: ["bankAccountBic", "bankAccountIban"],
  Interac: ["email"],
  BancontactCard: ["cardNumber", "cardExpMonth", "cardExpYear", "cardHolderName"],
  Becs: ["accountNumber", "bsbNumber", "bankAccountHolderName"],
  Ach: ["accountNumber", "routingNumber", "cardHolderName", "bankAccountHolderName"],
  Eft: ["accountNumber", "branchCode", "bankAccountHolderName"],
  Sepa: ["iban", "bankAccountHolderName"],
  Bacs: ["accountNumber", "sortCode", "bankAccountHolderName"],
  SepaGuaranteedDebit: ["iban", "bankAccountHolderName"],
  Givex: ["number", "cvc"],
  ProxyCardDetailsForNetworkTransactionId: ["cardNumber", "cardExpMonth", "cardExpYear", "nickName", "cardHolderName"],
  CardDetailsForNetworkTransactionId: ["cardNumber", "cardExpMonth", "cardExpYear", "nickName", "cardHolderName"],
  DecryptedWalletTokenDetailsForNetworkTransactionId: ["decryptedToken", "tokenExpMonth", "tokenExpYear", "cardHolderName", "deviceManufacturerIdentifier"],
  NetworkTokenData: ["tokenNumber", "tokenExpMonth", "tokenExpYear", "tokenCryptogram", "nickName", "cardHolderName"],
  Address: ["firstName", "lastName", "line1", "line2", "line3", "city", "state", "zipCode", "originZip", "email", "phoneNumber", "stateCodeIso"],
  Customer: ["email", "phoneNumber", "dateOfBirth"],
  CustomerDocumentDetails: ["documentNumber"],
  StudentDetails: ["studentEmail"],
  TicketDeliveryContact: ["email", "phoneNumber"],
  AirlinePassenger: ["passportNumber", "ticketNumber"],
  HostDetails: ["name"],
  Traveller: ["firstName", "lastName", "phoneNumber", "dateOfBirth", "loyaltyCard"],
  RentalData: ["renterName"],
  Driver: ["identificationNumber", "taxNumber"],
  Vehicle: ["vin"],
  Metadata: ["general"],
  ThreeDsSdkInformation: ["sdkEncData", "sdkServerSignedContent"],
  AccessToken: ["token"],
  BillingDescriptor: ["name", "city", "phone"],
  AuthenticationData: ["acsSignedContent"],
  MandateReferenceDetails: ["mandateMetadata"],
  ConnectorMandateReferenceId: ["mandateMetadata"],
  NetworkTokenWithNTI: ["tokenExpMonth", "tokenExpYear"],
  TaxInfo: ["customerTaxRegistrationId", "merchantTaxRegistrationId", "merchantVatRegistrationId"],
  WorldpayxmlDdcData: ["jwt"],
  WorldpayxmlChallengeData: ["jwt"],
  NmiData: ["publicKey"],
  NotifyConnectorRequest: ["connectorFeatureData"],
  FrmNotificationContent: ["connectorFeatureData"],
  AdditionalCardInfo: ["cardExpMonth", "cardExpYear", "cardHolderName"],
  AdditionalGooglePayInfo: ["email"],
  CustomerInfo: ["customerName", "customerEmail", "customerPhoneNumber", "customerBankId", "customerBankName"],
  AdyenClientAuthenticationResponse: ["sessionData"],
  CheckoutClientAuthenticationResponse: ["paymentSessionToken", "paymentSessionSecret"],
  CybersourceClientAuthenticationResponse: ["captureContext"],
  NuveiClientAuthenticationResponse: ["sessionToken"],
  MollieClientAuthenticationResponse: ["checkoutUrl"],
  GlobalpayClientAuthenticationResponse: ["accessToken"],
  BluesnapClientAuthenticationResponse: ["pfToken"],
  Shift4ClientAuthenticationResponse: ["clientSecret"],
  BankOfAmericaClientAuthenticationResponse: ["captureContext"],
  WellsfargoClientAuthenticationResponse: ["captureContext"],
  FiservClientAuthenticationResponse: ["sessionId"],
  ElavonClientAuthenticationResponse: ["sessionToken"],
  NoonClientAuthenticationResponse: ["checkoutUrl"],
  PaysafeClientAuthenticationResponse: ["paymentHandleToken"],
  BamboraapacClientAuthenticationResponse: ["token"],
  DatatransClientAuthenticationResponse: ["transactionId"],
  BamboraClientAuthenticationResponse: ["token"],
  PayloadClientAuthenticationResponse: ["clientToken"],
  MultisafepayClientAuthenticationResponse: ["apiToken"],
  NexixpayClientAuthenticationResponse: ["securityToken"],
  RevolutClientAuthenticationResponse: ["token"],
  PlaidClientAuthenticationResponse: ["linkToken"],
  StripeClientAuthenticationResponse: ["clientSecret"],
  GpayTokenParameters: ["publicKey"],
  SecretInfoToInitiateSdk: ["display", "payment"],
  RecipientBankAccountIban: ["iban"],
  RecipientBankAccountRoutingNumber: ["accountNumber", "routingNumber"],
  RecipientBankAccountBic: ["accountNumber", "bic"],
  RecipientBareAccountNumber: ["accountNumber"],
  RecipientBankAccountTruncatedPan: ["cardIsin", "last4"],
  RecipientAccount: ["cardNumber", "walletId", "email", "phoneNumber", "socialNetworkId"],
  RecipientDetails: ["phoneNumber", "taxId"],
  SenderAddress: ["line1", "line2", "line3", "city", "state", "zipCode"],
  IndividualSenderDetails: ["firstName", "lastName", "dateOfBirth", "email", "phoneNumber"],
  CorporateSenderDetails: ["companyName", "email", "phoneNumber"],
  PaymentServiceAuthorizeRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceAuthorizeResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest", "connectorFeatureData"],
  PaymentServiceGetRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceGetResponse: ["metadata", "rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest", "connectorFeatureData"],
  PaymentServiceVoidRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceVoidResponse: ["rawConnectorRequest", "typedConnectorRequest", "connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceReverseRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceReverseResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest: ["metadata", "connectorFeatureData"],
  MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse: ["accessToken"],
  MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest: ["connectorFeatureData"],
  PaymentSessionContext: ["metadata"],
  MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest: ["connectorFeatureData"],
  PaymentClientAuthenticationContext: ["metadata"],
  MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  PaymentServiceCaptureRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceCaptureResponse: ["rawConnectorRequest", "typedConnectorRequest", "connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceCreateOrderRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceCreateOrderResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceRefundRequest: ["metadata", "refundMetadata", "connectorFeatureData"],
  RefundResponse: ["email", "metadata", "refundMetadata", "acquirerReferenceNumber", "rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest", "stateMetadata"],
  RefundServiceVoidPostRefundRequest: ["refundMetadata", "connectorFeatureData"],
  DisputeResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceSetupRecurringRequest: ["metadata", "connectorFeatureData", "connectorTestingData"],
  PaymentServiceSetupRecurringResponse: ["rawConnectorRequest", "typedConnectorRequest", "connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  RecurringPaymentServiceChargeRequest: ["metadata", "connectorFeatureData", "email", "merchantAccountId", "connectorTestingData"],
  RecurringPaymentServiceChargeResponse: ["connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  RecurringPaymentServiceRevokeResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  PaymentMethodAuthenticationServicePreAuthenticateRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodAuthenticationServicePreAuthenticateResponse: ["connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentMethodAuthenticationServiceAuthenticateRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodAuthenticationServiceAuthenticateResponse: ["connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentMethodAuthenticationServicePostAuthenticateRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodAuthenticationServicePostAuthenticateResponse: ["connectorFeatureData", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceIncrementalAuthorizationRequest: ["connectorFeatureData"],
  PaymentServiceIncrementalAuthorizationResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  PaymentServiceVerifyRedirectResponseRequest: ["connectorFeatureData"],
  PaymentServiceVerifyRedirectResponseResponse: ["rawConnectorResponse", "typedConnectorResponse", "connectorFeatureData"],
  RefundServiceGetRequest: ["refundMetadata", "connectorFeatureData"],
  PaymentMethodServiceTokenizeRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodServiceCreateRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodServiceCreateResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  PaymentMethodServiceGetRequest: ["connectorFeatureData", "metadata"],
  PaymentMethodServiceGetAccountDetailsRequest: ["connectorFeatureData", "metadata"],
  PaymentMethodServiceGetResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  PaymentMethodServiceGetAccountDetailsResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  PaymentMethodServiceRefreshResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  WalletDetails: ["walletPin"],
  BankAccount: ["accountName", "accountId", "accountHolderNames"],
  BankAccountDetailsAch: ["accountNumber", "routingNumber"],
  BankAccountDetailsBacs: ["accountNumber", "sortCode"],
  BankAccountDetailsSepa: ["iban", "bic"],
  PaymentMethodServiceRechargeRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodServiceRechargeResponse: ["rawConnectorResponse", "typedConnectorResponse", "rawConnectorRequest", "typedConnectorRequest"],
  CustomerServiceCreateRequest: ["email", "phoneNumber", "metadata", "connectorFeatureData"],
  CustomerServiceGetRequest: ["email", "phoneNumber", "connectorFeatureData"],
  CustomerServiceUpdateRequest: ["email", "phoneNumber", "metadata", "connectorFeatureData"],
  StripeConfig: ["apiKey"],
  AciConfig: ["apiKey", "entityId"],
  BamboraConfig: ["merchantId", "apiKey"],
  BamboraapacConfig: ["username", "password", "accountNumber"],
  CalidaConfig: ["apiKey", "shopName"],
  CeleroConfig: ["apiKey"],
  NexinetsConfig: ["merchantId", "apiKey"],
  NexixpayConfig: ["apiKey"],
  RevolutConfig: ["secretApiKey", "signingSecret"],
  Revolv3Config: ["apiKey"],
  Shift4Config: ["apiKey"],
  StaxConfig: ["apiKey"],
  XenditConfig: ["apiKey"],
  HelcimConfig: ["apiKey"],
  MifinityConfig: ["key", "brandId", "destinationAccountNumber"],
  MultisafepayConfig: ["apiKey"],
  ScreenstreamConfig: ["apiKey"],
  AuthorizedotnetConfig: ["name", "transactionKey"],
  BraintreeConfig: ["publicKey", "privateKey", "merchantAccountId"],
  AirwallexConfig: ["apiKey", "clientId"],
  AuthipayConfig: ["apiKey", "apiSecret"],
  BillwerkConfig: ["apiKey", "publicApiKey"],
  BluesnapConfig: ["username", "password"],
  CashfreeConfig: ["appId", "secretKey"],
  CheckoutConfig: ["apiKey", "apiSecret", "processingChannelId", "connectorClientId", "connectorCurrencyAccountId"],
  CryptopayConfig: ["apiKey", "apiSecret"],
  DatatransConfig: ["merchantId", "password"],
  FiservemeaConfig: ["apiKey", "apiSecret"],
  FinixConfig: ["finixUserName", "finixPassword", "merchantIdentityId", "merchantId"],
  GlobalpayConfig: ["appId", "appKey", "accountName"],
  HipayConfig: ["apiKey", "apiSecret"],
  JpmorganConfig: ["clientId", "clientSecret", "thumbprint", "privateKey", "resourceId", "companyName", "productName", "merchantPurchaseDescription", "statementDescriptor"],
  MerchantIdEntry: ["value"],
  PaysafeCardAccountId: ["noThreeDs", "threeDs"],
  PaysafeAchAccountId: ["accountId"],
  PaysafeApplePayAccountId: ["encrypt", "decrypt"],
  PaysafeInteracAccountId: ["threeDs"],
  PaysafeRedirectAccountId: ["threeDs"],
  LoonioConfig: ["merchantId", "merchantToken"],
  DeutschebankConfig: ["customerIdentifier", "keyId", "signingPrivateKey", "clientCertificateBundle"],
  PaysafeConfig: ["username", "password"],
  PayuConfig: ["apiKey", "apiSecret"],
  PowertranzConfig: ["powerTranzId", "powerTranzPassword"],
  RapydConfig: ["accessKey", "secretKey"],
  WorldpayConfig: ["username", "password", "entityId", "merchantName"],
  AdyenConfig: ["apiKey", "merchantAccount", "reviewKey"],
  BankOfAmericaConfig: ["apiKey", "merchantAccount", "apiSecret"],
  BarclaycardConfig: ["apiKey", "merchantAccount", "apiSecret"],
  CybersourceConfig: ["apiKey", "merchantAccount", "apiSecret"],
  DlocalConfig: ["xLogin", "xTransKey", "secret"],
  ElavonConfig: ["sslMerchantId", "sslUserId", "sslPin", "sslVendorId"],
  FiservConfig: ["apiKey", "merchantAccount", "apiSecret", "terminalId"],
  GetnetConfig: ["apiKey", "apiSecret", "sellerId"],
  HyperpgConfig: ["username", "password", "merchantId"],
  IatapayConfig: ["clientId", "merchantId", "clientSecret"],
  NuveiConfig: ["merchantId", "merchantSiteId", "merchantSecret"],
  NovalnetConfig: ["productActivationKey", "paymentAccessKey", "tariffId"],
  NoonConfig: ["apiKey", "applicationIdentifier", "businessIdentifier"],
  RedsysConfig: ["merchantId", "terminalId", "sha256Pwd"],
  SilverflowConfig: ["apiKey", "apiSecret", "merchantAcceptorKey"],
  TrustpayConfig: ["apiKey", "projectId", "secretKey"],
  TrustpaymentsConfig: ["username", "password", "siteReference"],
  TsysConfig: ["deviceId", "transactionKey", "developerId"],
  WellsfargoConfig: ["apiKey", "merchantAccount", "apiSecret"],
  WorldpayvantivConfig: ["user", "password", "merchantId"],
  MerchantIdByCurrencyEntry: ["value"],
  WorldpayxmlConfig: ["apiUsername", "apiPassword", "merchantCode", "issuerId", "organizationalUnitId", "jwtMacKey"],
  ZiftConfig: ["userName", "password", "accountId"],
  FiservcommercehubConfig: ["apiKey", "secret", "merchantId", "terminalId"],
  AbsaSanlamConfig: ["apiKey", "merchantId"],
  GotymeSanlamConfig: ["apiKey"],
  ItaubankConfig: ["clientSecret", "clientId", "certificates", "privateKey"],
  SantanderConfig: ["clientId", "clientSecret", "certificates", "privateKey"],
  GigadatConfig: ["campaignId", "accessToken", "securityToken"],
  PhonepeConfig: ["merchantId", "saltKey", "saltIndex"],
  ForteConfig: ["apiAccessId", "organizationId", "locationId", "apiSecretKey"],
  VoltConfig: ["username", "password", "clientId", "clientSecret"],
  PayboxConfig: ["site", "rank", "key", "merchantId"],
  PaytmConfig: ["merchantId", "merchantKey", "website", "clientId"],
  CashtocodeCurrencyAuthData: ["passwordClassic", "passwordEvoucher", "usernameClassic", "usernameEvoucher", "merchantIdClassic", "merchantIdEvoucher"],
  MollieConfig: ["apiKey", "profileToken"],
  NmiConfig: ["apiKey", "publicKey"],
  PaymeConfig: ["sellerPaymeId", "paymeClientKey"],
  PayloadCurrencyAuthData: ["apiKey", "processingAccountId"],
  PlacetopayConfig: ["login", "tranKey"],
  EbanxConfig: ["apiKey"],
  FiuuConfig: ["merchantId", "verifyKey", "secretKey"],
  GlobepayConfig: ["apiKey"],
  CoinbaseConfig: ["apiKey"],
  CoingateConfig: ["apiKey"],
  PeachpaymentsConfig: ["apiKey", "tenantId", "clientMerchantReferenceId", "merchantPaymentMethodRouteId"],
  PproConfig: ["apiKey", "merchantId", "webhookSecret"],
  PaypalConfig: ["clientId", "clientSecret", "payerId"],
  TrustlyConfig: ["username", "password", "privateKey"],
  EasebuzzConfig: ["apiKey", "apiSalt"],
  TruelayerConfig: ["clientId", "clientSecret", "merchantAccountId", "accountHolderName", "privateKey", "kid"],
  PinelabsOnlineConfig: ["clientId", "clientSecret"],
  ImerchantsolutionsConfig: ["apiKey", "merchantId"],
  GivepaymentsConfig: ["apiKey"],
  AxisbankConfig: ["merchantKid", "juspayKid", "merchantPrivateKey", "juspayPublicKey"],
  MayaConfig: ["publicKey", "secretKey"],
  GlobalpaymentsRealexConfig: ["sharedSecret", "merchantId", "account", "refundPassword"],
  TsysTransitConfig: ["deviceId", "transactionKey", "developerId", "merchantStreetAddress", "customerServicePhoneNumber"],
  FlywireConfig: ["apiKey", "sharedSecret"],
  PlaidConfig: ["clientId", "secret"],
  AffirmConfig: ["publicKey", "privateKey"],
  TwocTwopPacoConfig: ["accessToken", "officeId", "pacoKid", "merchantSigningPrivateKey", "merchantEncryptionPrivateKey", "pacoSigningPublicKey", "pacoEncryptionPublicKey", "responseAudience"],
  TamaraConfig: ["apiKey"],
  InterpaymentsConfig: ["apiKey"],
  JuspayConfig: ["apiKey", "merchantId", "juspayEncryptionPublicKey", "responseDecryptionPrivateKey", "cardSyncKeyId"],
  QwikcilverConfig: ["bootstrapBearerToken", "terminalId", "username", "password"],
  PayconexConfig: ["apiKey", "accountId"],
  KountConfig: ["apiKey", "khashConfigKey"],
  NsureConfig: ["apiKey"],
  ClearsaleBrConfig: ["username", "password"],
  HyperswitchConfig: ["apiKey"],
  GlomopayConfig: ["apiKey"],
  GrabpayConfig: ["partnerId", "partnerSecret", "clientId", "clientSecret", "merchantId"],
  TesouroConfig: ["apiKey", "key1", "apiSecret"],
  BoostConfig: ["clientId", "merchantSecret", "publicKey"],
  CitigateConfig: ["apiKey", "key1"],
  PaynearmeConfig: ["apiKey", "key1"],
  IlixiumConfig: ["apiKey", "key1", "apiSecret"],
  ElavonPgConfig: ["apiKey", "key1"],
  GlobalpaymentsHeartlandConfig: ["apiKey"],
  MonerisConfig: ["clientSecret", "merchantId", "clientId"],
  EtisalatConfig: ["userName", "password", "customer"],
  MerchanteConfig: ["profileId", "profileKey"],
  WorldpayraftConfig: ["license", "merchantId", "stpBankId", "stpTerminalId"],
  JpmorganOrbitalConfig: ["username", "password", "merchantId"],
  SaferpayConfig: ["apiKey", "key1", "apiSecret", "key2"],
  TravelhubConfig: ["username", "password", "merchantId"],
  EronConfig: ["apiKey", "key1", "apiSecret"],
  PaydotcomConfig: ["apiKey"],
  PayhereConfig: ["appId", "merchantId", "appSecret", "merchantSecret"],
  NetceteraConfig: ["certificate", "privateKey"],
  BetterpaymentConfig: ["apiKey", "apiPassword", "webhookKey"],
  EcommpayConfig: ["projectId", "secretKey"],
  ReddotConfig: ["mid", "secret"],
  PayhoundConfig: ["apiKey", "apiSecret"],
  RevpayConfig: ["merchantId", "merchantKey", "keyIndex"],
  AsiapayConfig: ["merchantId", "loginId", "password", "secureHashSecret"],
  KgpConfig: ["apiKey", "publicKey"],
  FireConfig: ["clientId", "clientKey", "refreshToken", "icanTo"],
  IpayConfig: ["username", "password"],
  RapidconnectConfig: ["groupId", "terminalId", "tppId", "customerServicePhoneNumber", "merchantStreetAddress"],
  RapidconnectEcommerceConfig: ["merchantId", "datawireId"],
  PingpongConfig: ["accId", "clientId", "secretSalt"],
  PaymentServiceTokenAuthorizeRequest: ["connectorToken", "metadata", "connectorFeatureData"],
  PaymentServiceTokenSetupRecurringRequest: ["connectorToken", "metadata", "connectorFeatureData"],
  PaymentServiceProxyAuthorizeRequest: ["metadata", "connectorFeatureData"],
  PaymentServiceProxySetupRecurringRequest: ["metadata"],
  PaymentMethodServiceEligibilityRequest: ["metadata", "connectorFeatureData"],
  PaymentMethodServiceEligibilityResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  SplitSettlementVendor: ["splitMetadata"],
  SplitSettlementRefundVendor: ["splitMetadata"],
  AdditionalConnectorDetails: ["ewallet"],
  FrmServicePreRiskCheckRequest: ["metadata", "connectorFeatureData"],
  FrmServicePreRiskCheckResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  FrmServicePostRiskCheckRequest: ["metadata", "connectorFeatureData"],
  FrmServicePostRiskCheckResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  CompositeFrmPreRiskCheckRequest: ["metadata", "connectorFeatureData"],
  CompositeFrmPostRiskCheckRequest: ["metadata", "connectorFeatureData"],
  CardPayout: ["cardNumber", "cardExpMonth", "cardExpYear", "cardHolderName"],
  CardProxyPayout: ["cardNumber", "cardExpMonth", "cardExpYear", "cardHolderName"],
  AchBankTransferPayout: ["bankAccountNumber", "bankRoutingNumber"],
  BacsBankTransferPayout: ["bankAccountNumber", "bankSortCode"],
  SepaBankTransferPayout: ["iban", "bic", "accountHolderName"],
  PixBankTransferPayout: ["bankAccountNumber", "taxId", "ispb", "accountHolderName"],
  TesBankTransferPayout: ["bankAccountNumber", "accountHolderName", "taxId"],
  PixKeyBankTransferPayout: ["pixKey"],
  PixEmvBankTransferPayout: ["emv"],
  TedBankTransferPayout: ["ispb", "bankAccountNumber", "taxId", "accountHolderName"],
  TrustlyBankTransferPayout: ["iban", "bankAccountNumber", "bankNumber"],
  PayshapBankTransferPayout: ["bankAccountNumber", "accountHolderName"],
  PayshapProxyBankTransferPayout: ["cellphone", "shapId"],
  ApplePayDecrypt: ["dpan", "expiryMonth", "expiryYear", "cardHolderName"],
  GooglePayDecrypt: ["applicationPrimaryAccountNumber", "expiryMonth", "expiryYear", "cardHolderName"],
  Paypal: ["email", "telephoneNumber", "paypalId"],
  Venmo: ["telephoneNumber"],
  Mifinity: ["destinationAccount"],
  InteracPayout: ["email"],
  OpenBankingUkPayout: ["accountHolderName", "iban"],
  OpenBankingPayout: ["accountHolderName", "iban"],
  Passthrough: ["pspCustomerId"],
  PaysafeCardData: ["paysafecardAccountId"],
  PayoutServiceCreateRequest: ["connectorFeatureData", "accessToken", "payoutConnectorMetadata"],
  PayoutServiceTransferRequest: ["accessToken", "payoutConnectorMetadata"],
  PayoutServiceStageRequest: ["accessToken"],
  PayoutServiceStageResponse: ["connectorMetadata"],
  PayoutServiceGetRequest: ["accessToken"],
  PayoutServiceVoidRequest: ["connectorFeatureData", "accessToken"],
  PayoutServiceCreateLinkRequest: ["connectorFeatureData", "accessToken"],
  PayoutServiceCreateRecipientRequest: ["accessToken"],
  VendorDetails: ["vendorUrl", "vendorName", "statementDescriptor", "companyTaxId", "merchantSenderReferenceId"],
  IndividualDetails: ["firstName", "lastName", "phone", "ssnLast_4", "idNumber", "dateOfBirth", "tosAcceptanceIp", "merchantSenderReferenceId"],
  PayoutServiceCreateRecipientResponse: ["connectorMetadata"],
  PayoutServiceEnrollDisburseAccountRequest: ["accessToken"],
  PayoutMethodEligibilityRequest: ["connectorFeatureData", "accessToken"],
  PayoutMethodEligibilityResponse: ["connectorMetadata"],
  ConnectorError: ["rawConnectorResponse", "rawConnectorRequest"],
  SurchargeServiceCalculateRequest: ["postalCode"],
  DisputeServiceSubmitEvidenceRequest: ["customerEmailAddress", "customerName", "customerPurchaseIp"],
  DisputeServiceSubmitEvidenceResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  DisputeServiceDefendResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
  DisputeServiceAcceptResponse: ["rawConnectorRequest", "typedConnectorRequest", "rawConnectorResponse", "typedConnectorResponse"],
};

const _MSG_FIELD_TYPES: Record<string, Record<string, string>> = {
  PaymentMethod: { "card": "CardDetails", "cardRedirect": "CardRedirect", "cardWithNoCvc": "CardDetailsWithNoCvc", "cardProxy": "ProxyCardDetails", "walletProxy": "WalletProxyDetails", "token": "TokenPaymentMethodType", "applePaySdk": "AppleWallet", "googlePaySdk": "GoogleWallet", "paypalSdk": "PaypalSdkWallet", "pazeSdk": "PazeWallet", "samsungPaySdk": "SamsungWallet", "applePayThirdPartySdk": "ApplePayThirdPartySdkWallet", "googlePayThirdPartySdk": "GooglePayThirdPartySdkWallet", "amazonPayRedirect": "AmazonPayRedirectWallet", "paypalRedirect": "PaypalRedirectWallet", "aliPayRedirect": "AliPayRedirectWallet", "revolutPayRedirect": "RevolutPayRedirectWallet", "mifinityRedirect": "MifinityRedirectWallet", "bluecodeRedirect": "BluecodeRedirectWallet", "satispayRedirect": "SatispayRedirectWallet", "weroRedirect": "WeroRedirectWallet", "lazypayRedirect": "LazyPayRedirectWallet", "phonepeRedirect": "PhonePeRedirectWallet", "billdeskRedirect": "BillDeskRedirectWallet", "cashfreeRedirect": "CashfreeRedirectWallet", "payuRedirect": "PayURedirectWallet", "easebuzzRedirect": "EaseBuzzRedirectWallet", "kakaoPayRedirect": "KakaoPayRedirectWallet", "mbWayRedirect": "MbWayRedirectWallet", "momoRedirect": "MomoRedirectWallet", "touchNGoRedirect": "TouchNGoRedirectWallet", "twintRedirect": "TwintRedirectWallet", "vippsRedirect": "VippsRedirectWallet", "weChatPayRedirect": "WeChatPayRedirectWallet", "aliPayHkRedirect": "AliPayHKRedirectWallet", "danaRedirect": "DanaRedirectWallet", "gcashRedirect": "GcashRedirectWallet", "goPayRedirect": "GoPayRedirectWallet", "mobilePayRedirect": "MobilePayRedirectWallet", "venmoRedirect": "VenmoRedirectWallet", "skrillRedirect": "SkrillRedirectWallet", "payseraRedirect": "PayseraRedirectWallet", "paymayaRedirect": "PaymayaRedirectWallet", "grabpayRedirect": "GrabpayRedirectWallet", "netellerRedirect": "NetellerRedirectWallet", "linePayRedirect": "LinePayRedirectWallet", "payhereRedirect": "PayhereRedirectWallet", "boostRedirect": "BoostRedirectWallet", "aliPayPlusRedirect": "AliPayPlusRedirectWallet", "paypayRedirect": "PaypayRedirectWallet", "naverpayRedirect": "NaverpayRedirectWallet", "truemoneyWalletRedirect": "TruemoneyRedirectWallet", "rabbitLinePayRedirect": "RabbitLinePayRedirectWallet", "qwikcilverWalletDirect": "QwikcilverDirectWallet", "revolutPay": "RevolutPayWallet", "mbWay": "MBWay", "satispay": "Satispay", "wero": "Wero", "cashappQr": "CashappQrWallet", "weChatPayQr": "WeChatPayQrWallet", "swishQr": "SwishQrWallet", "satispayQr": "SatispayQr", "truemoneyWalletQr": "TruemoneyQrWallet", "rabbitLinePayQr": "RabbitLinePayQrWallet", "aliPayHkQr": "AliPayHKQrWallet", "satispayIntent": "SatispayIntent", "upiCollect": "UpiCollect", "upiIntent": "UpiIntent", "upiQr": "UpiQr", "onlineBankingThailand": "OnlineBankingThailand", "onlineBankingCzechRepublic": "OnlineBankingCzechRepublic", "onlineBankingFinland": "OnlineBankingFinland", "onlineBankingFpx": "OnlineBankingFPX", "onlineBankingPoland": "OnlineBankingPoland", "onlineBankingSlovakia": "OnlineBankingSlovakia", "openBankingUk": "OpenBankingUK", "openBankingPis": "OpenBankingPIS", "localBankRedirect": "LocalBankRedirect", "ideal": "Ideal", "sofort": "Sofort", "trustly": "Trustly", "giropay": "Giropay", "eps": "Eps", "przelewy24": "Przelewy24", "pse": "Pse", "bancontactCard": "BancontactCard", "bancontactIntent": "BancontactIntent", "bancontactQr": "BancontactQr", "blik": "Blik", "openBanking": "OpenBanking", "interac": "Interac", "bizum": "Bizum", "eftBankRedirect": "EftBankRedirect", "duitNow": "DuitNow", "crypto": "CryptoCurrency", "classicReward": "ClassicReward", "eVoucher": "EVoucher", "instantBankTransfer": "InstantBankTransfer", "achBankTransfer": "AchBankTransfer", "sepaBankTransfer": "SepaBankTransfer", "bacsBankTransfer": "BacsBankTransfer", "multibancoBankTransfer": "MultibancoBankTransfer", "instantBankTransferFinland": "InstantBankTransferFinland", "instantBankTransferPoland": "InstantBankTransferPoland", "pix": "PixPayment", "permataBankTransfer": "PermataBankTransfer", "bcaBankTransfer": "BCABankTransfer", "bniVaBankTransfer": "BNIVaBankTransfer", "briVaBankTransfer": "BRIVaBankTransfer", "cimbVaBankTransfer": "CIMBVaBankTransfer", "danamonVaBankTransfer": "DanamonVaBankTransfer", "mandiriVaBankTransfer": "MandiriVaBankTransfer", "localBankTransfer": "LocalBankTransfer", "indonesianBankTransfer": "IndonesianBankTransfer", "ach": "Ach", "sepa": "Sepa", "bacs": "Bacs", "becs": "Becs", "sepaGuaranteedDebit": "SepaGuaranteedDebit", "eft": "Eft", "affirm": "Affirm", "afterpayClearpay": "AfterpayClearpay", "klarna": "Klarna", "alma": "Alma", "tamaraRedirect": "TamaraRedirect", "atome": "Atome", "cardDetailsForNetworkTransactionId": "CardDetailsForNetworkTransactionId", "networkToken": "NetworkTokenData", "decryptedWalletTokenDetailsForNetworkTransactionId": "DecryptedWalletTokenDetailsForNetworkTransactionId", "proxyCardDetailsForNetworkTransactionId": "ProxyCardDetailsForNetworkTransactionId", "givex": "Givex", "paySafeCard": "PaySafeCard", "boleto": "Boleto", "efecty": "Efecty", "pagoEfectivo": "PagoEfectivo", "redCompra": "RedCompra", "redPagos": "RedPagos", "alfamart": "Alfamart", "indomaret": "Indomaret", "oxxo": "Oxxo", "sevenEleven": "SevenEleven", "lawson": "Lawson", "miniStop": "MiniStop", "familyMart": "FamilyMart", "seicomart": "Seicomart", "payEasy": "PayEasy", "netbanking": "NetbankingPayment" },
  PaymentMethod: { "card": "CardDetails", "cardRedirect": "CardRedirect", "cardWithNoCvc": "CardDetailsWithNoCvc", "cardProxy": "ProxyCardDetails", "walletProxy": "WalletProxyDetails", "token": "TokenPaymentMethodType", "applePaySdk": "AppleWallet", "googlePaySdk": "GoogleWallet", "paypalSdk": "PaypalSdkWallet", "pazeSdk": "PazeWallet", "samsungPaySdk": "SamsungWallet", "applePayThirdPartySdk": "ApplePayThirdPartySdkWallet", "googlePayThirdPartySdk": "GooglePayThirdPartySdkWallet", "amazonPayRedirect": "AmazonPayRedirectWallet", "paypalRedirect": "PaypalRedirectWallet", "aliPayRedirect": "AliPayRedirectWallet", "revolutPayRedirect": "RevolutPayRedirectWallet", "mifinityRedirect": "MifinityRedirectWallet", "bluecodeRedirect": "BluecodeRedirectWallet", "satispayRedirect": "SatispayRedirectWallet", "weroRedirect": "WeroRedirectWallet", "lazypayRedirect": "LazyPayRedirectWallet", "phonepeRedirect": "PhonePeRedirectWallet", "billdeskRedirect": "BillDeskRedirectWallet", "cashfreeRedirect": "CashfreeRedirectWallet", "payuRedirect": "PayURedirectWallet", "easebuzzRedirect": "EaseBuzzRedirectWallet", "kakaoPayRedirect": "KakaoPayRedirectWallet", "mbWayRedirect": "MbWayRedirectWallet", "momoRedirect": "MomoRedirectWallet", "touchNGoRedirect": "TouchNGoRedirectWallet", "twintRedirect": "TwintRedirectWallet", "vippsRedirect": "VippsRedirectWallet", "weChatPayRedirect": "WeChatPayRedirectWallet", "aliPayHkRedirect": "AliPayHKRedirectWallet", "danaRedirect": "DanaRedirectWallet", "gcashRedirect": "GcashRedirectWallet", "goPayRedirect": "GoPayRedirectWallet", "mobilePayRedirect": "MobilePayRedirectWallet", "venmoRedirect": "VenmoRedirectWallet", "skrillRedirect": "SkrillRedirectWallet", "payseraRedirect": "PayseraRedirectWallet", "paymayaRedirect": "PaymayaRedirectWallet", "grabpayRedirect": "GrabpayRedirectWallet", "netellerRedirect": "NetellerRedirectWallet", "linePayRedirect": "LinePayRedirectWallet", "payhereRedirect": "PayhereRedirectWallet", "boostRedirect": "BoostRedirectWallet", "aliPayPlusRedirect": "AliPayPlusRedirectWallet", "paypayRedirect": "PaypayRedirectWallet", "naverpayRedirect": "NaverpayRedirectWallet", "truemoneyWalletRedirect": "TruemoneyRedirectWallet", "rabbitLinePayRedirect": "RabbitLinePayRedirectWallet", "qwikcilverWalletDirect": "QwikcilverDirectWallet", "revolutPay": "RevolutPayWallet", "mbWay": "MBWay", "satispay": "Satispay", "wero": "Wero", "cashappQr": "CashappQrWallet", "weChatPayQr": "WeChatPayQrWallet", "swishQr": "SwishQrWallet", "satispayQr": "SatispayQr", "truemoneyWalletQr": "TruemoneyQrWallet", "rabbitLinePayQr": "RabbitLinePayQrWallet", "aliPayHkQr": "AliPayHKQrWallet", "satispayIntent": "SatispayIntent", "upiCollect": "UpiCollect", "upiIntent": "UpiIntent", "upiQr": "UpiQr", "onlineBankingThailand": "OnlineBankingThailand", "onlineBankingCzechRepublic": "OnlineBankingCzechRepublic", "onlineBankingFinland": "OnlineBankingFinland", "onlineBankingFpx": "OnlineBankingFPX", "onlineBankingPoland": "OnlineBankingPoland", "onlineBankingSlovakia": "OnlineBankingSlovakia", "openBankingUk": "OpenBankingUK", "openBankingPis": "OpenBankingPIS", "localBankRedirect": "LocalBankRedirect", "ideal": "Ideal", "sofort": "Sofort", "trustly": "Trustly", "giropay": "Giropay", "eps": "Eps", "przelewy24": "Przelewy24", "pse": "Pse", "bancontactCard": "BancontactCard", "bancontactIntent": "BancontactIntent", "bancontactQr": "BancontactQr", "blik": "Blik", "openBanking": "OpenBanking", "interac": "Interac", "bizum": "Bizum", "eftBankRedirect": "EftBankRedirect", "duitNow": "DuitNow", "crypto": "CryptoCurrency", "classicReward": "ClassicReward", "eVoucher": "EVoucher", "instantBankTransfer": "InstantBankTransfer", "achBankTransfer": "AchBankTransfer", "sepaBankTransfer": "SepaBankTransfer", "bacsBankTransfer": "BacsBankTransfer", "multibancoBankTransfer": "MultibancoBankTransfer", "instantBankTransferFinland": "InstantBankTransferFinland", "instantBankTransferPoland": "InstantBankTransferPoland", "pix": "PixPayment", "permataBankTransfer": "PermataBankTransfer", "bcaBankTransfer": "BCABankTransfer", "bniVaBankTransfer": "BNIVaBankTransfer", "briVaBankTransfer": "BRIVaBankTransfer", "cimbVaBankTransfer": "CIMBVaBankTransfer", "danamonVaBankTransfer": "DanamonVaBankTransfer", "mandiriVaBankTransfer": "MandiriVaBankTransfer", "localBankTransfer": "LocalBankTransfer", "indonesianBankTransfer": "IndonesianBankTransfer", "ach": "Ach", "sepa": "Sepa", "bacs": "Bacs", "becs": "Becs", "sepaGuaranteedDebit": "SepaGuaranteedDebit", "eft": "Eft", "affirm": "Affirm", "afterpayClearpay": "AfterpayClearpay", "klarna": "Klarna", "alma": "Alma", "tamaraRedirect": "TamaraRedirect", "atome": "Atome", "cardDetailsForNetworkTransactionId": "CardDetailsForNetworkTransactionId", "networkToken": "NetworkTokenData", "decryptedWalletTokenDetailsForNetworkTransactionId": "DecryptedWalletTokenDetailsForNetworkTransactionId", "proxyCardDetailsForNetworkTransactionId": "ProxyCardDetailsForNetworkTransactionId", "givex": "Givex", "paySafeCard": "PaySafeCard", "boleto": "Boleto", "efecty": "Efecty", "pagoEfectivo": "PagoEfectivo", "redCompra": "RedCompra", "redPagos": "RedPagos", "alfamart": "Alfamart", "indomaret": "Indomaret", "oxxo": "Oxxo", "sevenEleven": "SevenEleven", "lawson": "Lawson", "miniStop": "MiniStop", "familyMart": "FamilyMart", "seicomart": "Seicomart", "payEasy": "PayEasy", "netbanking": "NetbankingPayment" },
  WalletProxyDetails: { "applePay": "WalletProxyApplePayDetails", "googlePay": "WalletProxyGooglePayDetails" },
  AppleWallet: { "paymentData": "PaymentData", "paymentMethod": "PaymentMethod" },
  PaymentData: { "decryptedData": "ApplePayDecryptedData" },
  ApplePayDecryptedData: { "paymentData": "ApplePayCryptogramData" },
  GoogleWallet: { "info": "PaymentMethodInfo", "tokenizationData": "TokenizationData" },
  PaymentMethodInfo: { "assuranceDetails": "AssuranceDetails" },
  TokenizationData: { "decryptedData": "GooglePayDecryptedData", "encryptedData": "GooglePayEncryptedTokenizationData" },
  SamsungWallet: { "paymentCredential": "PaymentCredential" },
  PaymentCredential: { "tokenData": "TokenData" },
  PazeWallet: { "decryptedData": "PazeDecryptedData" },
  PazeConsumer: { "mobileNumber": "PazePhoneNumber" },
  PazeDecryptedData: { "token": "PazeToken", "dynamicData": "PazeDynamicData", "billingAddress": "PazeAddress", "consumer": "PazeConsumer" },
  Customer: { "customerDocumentDetails": "CustomerDocumentDetails" },
  DomainData: { "airlineData": "AirlineData", "educationData": "EducationData", "hotelData": "HotelData", "travelData": "TravelData", "salesData": "SalesData", "rentalData": "RentalData" },
  EducationData: { "studentDetails": "StudentDetails" },
  AirlineData: { "ticketIssueAddress": "Address", "totalFare": "Money", "totalTaxes": "Money", "totalFee": "Money", "boardingFee": "Money", "flightSegments": "AirlineSegment", "passengers": "AirlinePassenger", "flightJourneys": "AirlineJourneyDetails" },
  AirlineJourneyDetails: { "departure": "AirlineLocation", "arrival": "AirlineLocation" },
  AirlineSegment: { "departure": "AirlineLocation", "arrival": "AirlineLocation", "fareAmount": "Money", "feeAmount": "Money", "taxAmount": "Money", "ticketDeliveryRecipient": "TicketDeliveryContact" },
  AirlinePassenger: { "customer": "Customer" },
  HotelData: { "ticketDeliveryRecipient": "TicketDeliveryContact", "insurances": "InsuranceDetails", "bookingAmount": "Money", "taxItems": "TaxItem", "extraCharges": "ExtraCharge", "prepaidAmount": "Money", "cashAdvances": "Money", "hotelSegments": "HotelSegment" },
  HotelSegment: { "guests": "Customer", "host": "HostDetails", "dailyRate": "Money" },
  TravelData: { "travelSegments": "TravelSegment" },
  TravelSegment: { "passengers": "Traveller" },
  Traveller: { "document": "CustomerDocumentDetails" },
  RentalData: { "pickup": "Address", "dropoff": "Address", "drivers": "Driver", "vehicle": "Vehicle", "insurances": "InsuranceDetails", "rentalAmount": "Money", "ratePerUnit": "Money", "taxItems": "TaxItem", "extraCharges": "ExtraCharge", "distance": "TotalDistance" },
  Driver: { "driver": "Customer" },
  InsuranceDetails: { "price": "Money" },
  TaxItem: { "amount": "Money" },
  ExtraCharge: { "amount": "Money" },
  CurrencyConversionQuote: { "merchantOrderAmount": "Money", "markupAmount": "Money" },
  CurrencyConversionData: { "quote": "CurrencyConversionQuote" },
  ErrorInfo: { "unifiedDetails": "UnifiedErrorDetails", "issuerDetails": "IssuerErrorDetails", "connectorDetails": "ConnectorErrorDetails" },
  IssuerErrorDetails: { "networkDetails": "NetworkErrorDetails" },
  ConnectorErrorDetails: { "status": "FlowStatus" },
  Identifier: { "noResponseIdMarker": "Empty" },
  ThreeDsSdkInformation: { "sdkEphemPubKey": "ThreeDsSdkEphemeralPublicKey", "deviceDetails": "ThreeDsSdkDeviceDetails" },
  ConnectorState: { "accessToken": "AccessToken" },
  NetworkParams: { "cartesBancaires": "CartesBancairesParams" },
  AuthenticationData: { "networkParams": "NetworkParams" },
  CustomerAcceptance: { "onlineMandateDetails": "OnlineMandate" },
  MandateAmountData: { "amountMoney": "Money", "initialBillingAmount": "Money" },
  MandateType: { "singleUse": "MandateAmountData", "multiUse": "MandateAmountData" },
  SetupMandateDetails: { "customerAcceptance": "CustomerAcceptance", "mandateType": "MandateType" },
  MandateReference: { "connectorMandateId": "ConnectorMandateReferenceId", "networkMandateId": "NetworkMandateId", "networkTokenWithNti": "NetworkTokenWithNTI" },
  PaymentAddress: { "shippingAddress": "Address", "billingAddress": "Address" },
  OrderInfo: { "orderDetails": "OrderDetailsWithAmount" },
  L2L3Data: { "orderInfo": "OrderInfo", "taxInfo": "TaxInfo", "customerInfo": "Customer", "shippingDetails": "Address", "billingDetails": "Address" },
  RedirectionResponse: { "payload": "PayloadEntry" },
  RedirectForm: { "form": "FormData", "html": "HtmlData", "uri": "UriData", "braintree": "BraintreeData", "mifinity": "MifinityData", "nmi": "NmiData", "hostedIframe": "HostedIframeData", "qrData": "QrData", "script": "ScriptData", "worldpayxmlDdc": "WorldpayxmlDdcData", "worldpayxmlChallenge": "WorldpayxmlChallengeData" },
  FormData: { "formFields": "FormFieldsEntry" },
  NmiData: { "amount": "Money" },
  RequestDetails: { "headers": "HeadersEntry" },
  NotifyConnectorRequest: { "content": "NotifyConnectorContent", "state": "ConnectorState" },
  NotifyConnectorContent: { "surchargeContent": "SurchargeContent", "frmNotification": "FrmNotificationContent" },
  FrmNotificationContent: { "amount": "Money", "paymentDetails": "FrmPaymentDetails", "refund": "FrmRefundDetails", "chargeback": "FrmChargebackDetails", "merchantDetails": "MerchantDetails" },
  NotifyConnectorResponse: { "error": "ErrorInfo" },
  AdditionalCardInfo: { "paymentChecks": "CardPaymentChecks" },
  AdditionalApplePayInfo: { "cardInfo": "AdditionalCardInfo" },
  AdditionalGooglePayInfo: { "cardInfo": "AdditionalCardInfo" },
  AdditionalWalletInfo: { "applePay": "AdditionalApplePayInfo", "googlePay": "AdditionalGooglePayInfo" },
  AdditionalPaymentData: { "card": "AdditionalCardInfo", "wallet": "AdditionalWalletInfo" },
  InteracCustomerInfo: { "customerInfo": "CustomerInfo" },
  BankRedirectConnectorResponse: { "interac": "InteracCustomerInfo" },
  AdditionalPaymentMethodConnectorResponse: { "card": "CardConnectorResponse", "upi": "UpiConnectorResponse", "googlePay": "GooglePayConnectorResponse", "applePay": "ApplePayConnectorResponse", "bankRedirect": "BankRedirectConnectorResponse" },
  ConnectorResponseData: { "additionalPaymentMethodData": "AdditionalPaymentMethodConnectorResponse", "extendedAuthorizationResponseData": "ExtendedAuthorizationResponseData" },
  PaymentMethodUpdate: { "card": "CardDetailUpdate" },
  ClientAuthenticationTokenData: { "googlePay": "GpayClientAuthenticationResponse", "paypal": "PaypalClientAuthenticationResponse", "applePay": "ApplepayClientAuthenticationResponse", "connectorSpecific": "ConnectorSpecificClientAuthenticationResponse", "authenticatorConnectorSpecific": "AuthenticatorConnectorSpecificClientAuthenticationResponse" },
  AuthenticatorConnectorSpecificClientAuthenticationResponse: { "plaid": "PlaidClientAuthenticationResponse" },
  ConnectorSpecificClientAuthenticationResponse: { "stripe": "StripeClientAuthenticationResponse", "adyen": "AdyenClientAuthenticationResponse", "checkout": "CheckoutClientAuthenticationResponse", "cybersource": "CybersourceClientAuthenticationResponse", "nuvei": "NuveiClientAuthenticationResponse", "mollie": "MollieClientAuthenticationResponse", "globalpay": "GlobalpayClientAuthenticationResponse", "bluesnap": "BluesnapClientAuthenticationResponse", "rapyd": "RapydClientAuthenticationResponse", "shift4": "Shift4ClientAuthenticationResponse", "bankOfAmerica": "BankOfAmericaClientAuthenticationResponse", "wellsfargo": "WellsfargoClientAuthenticationResponse", "fiserv": "FiservClientAuthenticationResponse", "elavon": "ElavonClientAuthenticationResponse", "noon": "NoonClientAuthenticationResponse", "paysafe": "PaysafeClientAuthenticationResponse", "bamboraapac": "BamboraapacClientAuthenticationResponse", "jpmorgan": "JpmorganClientAuthenticationResponse", "billwerk": "BillwerkClientAuthenticationResponse", "datatrans": "DatatransClientAuthenticationResponse", "bambora": "BamboraClientAuthenticationResponse", "payload": "PayloadClientAuthenticationResponse", "multisafepay": "MultisafepayClientAuthenticationResponse", "nexinets": "NexinetsClientAuthenticationResponse", "nexixpay": "NexixpayClientAuthenticationResponse", "revolut": "RevolutClientAuthenticationResponse" },
  GpayClientAuthenticationResponse: { "googlePaySession": "GooglePaySessionResponse" },
  GooglePaySessionResponse: { "merchantInfo": "GpayMerchantInfo", "shippingAddressParameters": "GpayShippingAddressParameters", "allowedPaymentMethods": "GpayAllowedPaymentMethods", "transactionInfo": "GpayTransactionInfo", "secrets": "SecretInfoToInitiateSdk" },
  GpayAllowedPaymentMethods: { "parameters": "GpayAllowedMethodsParameters", "tokenizationSpecification": "GpayTokenizationSpecification" },
  GpayAllowedMethodsParameters: { "billingAddressParameters": "GpayBillingAddressParameters" },
  GpayTokenizationSpecification: { "parameters": "GpayTokenParameters" },
  ApplepayClientAuthenticationResponse: { "sessionResponse": "ApplePaySessionResponse", "paymentRequestData": "ApplePayPaymentRequest" },
  ApplePaySessionResponse: { "thirdPartySdk": "ThirdPartySdkSessionResponse" },
  ThirdPartySdkSessionResponse: { "secrets": "SecretInfoToInitiateSdk" },
  ApplePayPaymentRequest: { "total": "AmountInfo" },
  ApplePayRecurringPaymentRequest: { "regularBilling": "ApplePayRegularBillingRequest" },
  PaypalClientAuthenticationResponse: { "transactionInfo": "PaypalTransactionInfo" },
  RecipientBankAccount: { "iban": "RecipientBankAccountIban", "routingNumber": "RecipientBankAccountRoutingNumber", "bic": "RecipientBankAccountBic", "accountNumber": "RecipientBareAccountNumber", "truncatedPan": "RecipientBankAccountTruncatedPan" },
  RecipientAccount: { "bankAccount": "RecipientBankAccount" },
  RecipientDetails: { "account": "RecipientAccount", "address": "Address" },
  IndividualSenderDetails: { "address": "SenderAddress" },
  CorporateSenderDetails: { "address": "SenderAddress" },
  SenderDetails: { "individual": "IndividualSenderDetails", "corporate": "CorporateSenderDetails" },
  PaymentServiceAuthorizeRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "authenticationData": "AuthenticationData", "customerAcceptance": "CustomerAcceptance", "browserInfo": "BrowserInformation", "setupMandateDetails": "SetupMandateDetails", "billingDescriptor": "BillingDescriptor", "state": "ConnectorState", "orderDetails": "OrderDetailsWithAmount", "redirectionResponse": "RedirectionResponse", "l2L3Data": "L2L3Data", "domainData": "DomainData", "splitPayments": "SplitPaymentsDetails", "splitSettlement": "SplitSettlement", "surchargeAmount": "Money", "partnerMerchantIdentifierDetails": "PartnerMerchantIdentifierDetails", "currencyConversionData": "CurrencyConversionData", "recipientDetails": "RecipientDetails", "additionalConnectorDetails": "AdditionalConnectorDetails", "riskAssessmentData": "RiskAssessmentData", "integritySpecifications": "IntegritySpecifications", "senderDetails": "SenderDetails", "merchantDetails": "MerchantDetails" },
  PartnerMerchantIdentifierDetails: { "partnerDetails": "PartnerApplicationDetails", "merchantDetails": "MerchantApplicationDetails" },
  PaymentServiceAuthorizeResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "redirectionData": "RedirectForm", "state": "ConnectorState", "authorizedMoney": "Money", "mandateReference": "MandateReference", "connectorResponse": "ConnectorResponseData", "splits": "ConnectorSplitResponseData", "splitSettlement": "SplitSettlementResponse", "mandateReferenceDetails": "MandateReferenceDetails", "rawConnectorStatus": "RawConnectorStatus" },
  PaymentServiceGetRequest: { "amount": "Money", "state": "ConnectorState", "splitPayments": "SplitPaymentsDetails", "mandateReference": "ConnectorMandateReferenceId", "integritySpecifications": "IntegritySpecifications", "additionalConnectorDetails": "AdditionalConnectorDetails" },
  PaymentServiceGetResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "mandateReference": "MandateReference", "amount": "Money", "connectorResponse": "ConnectorResponseData", "state": "ConnectorState", "redirectionData": "RedirectForm", "paymentMethodUpdate": "PaymentMethodUpdate", "splits": "ConnectorSplitResponseData", "splitSettlement": "SplitSettlementResponse", "mandateReferenceDetails": "MandateReferenceDetails", "rawConnectorStatus": "RawConnectorStatus", "connectorReturnedPaymentMethodDetails": "PaymentMethod", "capturedMoney": "Money", "capturableMoney": "Money", "authorizedMoney": "Money" },
  OriginalAuthorizationData: { "additionalPaymentData": "AdditionalPaymentData", "customerAcceptance": "CustomerAcceptance" },
  PaymentServiceVoidRequest: { "browserInfo": "BrowserInformation", "amount": "Money", "state": "ConnectorState", "splitPayments": "SplitPaymentsDetails", "paymentMethod": "PaymentMethod", "originalAuthorizationData": "OriginalAuthorizationData" },
  PaymentServiceVoidResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "state": "ConnectorState", "mandateReference": "MandateReference", "splits": "ConnectorSplitResponseData", "mandateReferenceDetails": "MandateReferenceDetails", "rawConnectorStatus": "RawConnectorStatus" },
  PaymentServiceReverseRequest: { "browserInfo": "BrowserInformation", "amount": "Money", "paymentMethod": "PaymentMethod", "state": "ConnectorState", "originalAuthorizationData": "OriginalAuthorizationData" },
  PaymentServiceReverseResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "rawConnectorStatus": "RawConnectorStatus" },
  MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse: { "error": "ErrorInfo" },
  MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest: { "state": "ConnectorState", "payment": "PaymentSessionContext" },
  PaymentSessionContext: { "amount": "Money", "browserInfo": "BrowserInformation", "customer": "Customer", "address": "PaymentAddress" },
  MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse: { "error": "ErrorInfo" },
  MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest: { "payment": "PaymentClientAuthenticationContext", "authenticator": "AuthenticatorClientAuthenticationContext", "permissions": "Permissions" },
  PaymentClientAuthenticationContext: { "amount": "Money", "customer": "Customer" },
  OsBasedReturnUrl: { "returnUrlMap": "ReturnUrlMapEntry" },
  AuthenticatorClientAuthenticationContext: { "customer": "Customer", "osBasedReturnUrl": "OsBasedReturnUrl" },
  MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse: { "sessionData": "ClientAuthenticationTokenData", "error": "ErrorInfo" },
  PaymentServiceCaptureRequest: { "amountToCapture": "Money", "multipleCaptureData": "MultipleCaptureRequestData", "browserInfo": "BrowserInformation", "state": "ConnectorState", "orderTaxAmount": "Money", "splitPayments": "SplitPaymentsDetails", "splitSettlement": "SplitSettlement", "paymentMethod": "PaymentMethod", "integritySpecifications": "IntegritySpecifications", "currencyConversionData": "CurrencyConversionData", "domainData": "DomainData", "totalAuthorizedAmount": "Money", "originalAuthorizationData": "OriginalAuthorizationData" },
  PaymentServiceCaptureResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "state": "ConnectorState", "mandateReference": "MandateReference", "connectorResponse": "ConnectorResponseData", "splits": "ConnectorSplitResponseData", "splitSettlement": "SplitSettlementResponse", "mandateReferenceDetails": "MandateReferenceDetails", "rawConnectorStatus": "RawConnectorStatus" },
  PaymentServiceCreateOrderRequest: { "amount": "Money", "state": "ConnectorState", "orderDetails": "OrderDetailsWithAmount", "customer": "Customer" },
  PaymentServiceCreateOrderResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "sessionData": "ClientAuthenticationTokenData", "rawConnectorStatus": "RawConnectorStatus" },
  PaymentServiceRefundRequest: { "refundAmount": "Money", "browserInfo": "BrowserInformation", "state": "ConnectorState", "paymentMethod": "PaymentMethod", "splitRefunds": "SplitRefundsDetails", "splitSettlementRefund": "SplitSettlementRefund", "currencyConversionData": "CurrencyConversionData" },
  RefundResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "refundAmount": "Money", "state": "ConnectorState", "rawConnectorStatus": "RawConnectorStatus", "splitSettlement": "SplitSettlementResponse" },
  RefundServiceVoidPostRefundRequest: { "browserInfo": "BrowserInformation", "state": "ConnectorState", "paymentMethod": "PaymentMethod", "refundAmount": "Money" },
  PaymentServiceDisputeRequest: { "state": "ConnectorState" },
  DisputeResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "disputeAmount": "Money", "evidenceDocuments": "EvidenceDocument", "additionalDetails": "DisputeAdditionalDetails" },
  DisputeAdditionalDetails: { "networkDetails": "DisputeNetworkDetails" },
  DisputeNetworkDetails: { "visa": "VisaDisputeDetails" },
  VisaDisputeDetails: { "rapidDisputeResolution": "RapidDisputeResolution" },
  PaymentServiceSetupRecurringRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "authenticationData": "AuthenticationData", "customerAcceptance": "CustomerAcceptance", "browserInfo": "BrowserInformation", "billingDescriptor": "BillingDescriptor", "state": "ConnectorState", "l2L3Data": "L2L3Data", "setupMandateDetails": "SetupMandateDetails", "partnerMerchantIdentifierDetails": "PartnerMerchantIdentifierDetails", "recipientDetails": "RecipientDetails", "additionalConnectorDetails": "AdditionalConnectorDetails", "splitPayments": "SplitPaymentsDetails", "senderDetails": "SenderDetails" },
  PaymentServiceSetupRecurringResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "mandateReference": "MandateReference", "redirectionData": "RedirectForm", "connectorResponse": "ConnectorResponseData", "state": "ConnectorState", "splits": "ConnectorSplitResponseData", "mandateReferenceDetails": "MandateReferenceDetails", "rawConnectorStatus": "RawConnectorStatus" },
  RecurringPaymentServiceChargeRequest: { "connectorRecurringPaymentId": "MandateReference", "amount": "Money", "paymentMethod": "PaymentMethod", "address": "PaymentAddress", "browserInfo": "BrowserInformation", "state": "ConnectorState", "originalPaymentAuthorizedAmount": "Money", "billingDescriptor": "BillingDescriptor", "authenticationData": "AuthenticationData", "customer": "Customer", "l2L3Data": "L2L3Data", "customerDocumentDetails": "CustomerDocumentDetails", "additionalPaymentData": "AdditionalPaymentData", "splitPayments": "SplitPaymentsDetails", "splitSettlement": "SplitSettlement", "partnerMerchantIdentifierDetails": "PartnerMerchantIdentifierDetails", "recipientDetails": "RecipientDetails", "additionalConnectorDetails": "AdditionalConnectorDetails", "integritySpecifications": "IntegritySpecifications", "currencyConversionData": "CurrencyConversionData", "senderDetails": "SenderDetails" },
  RecurringPaymentServiceChargeResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "mandateReference": "MandateReference", "state": "ConnectorState", "connectorResponse": "ConnectorResponseData", "splits": "ConnectorSplitResponseData", "splitSettlement": "SplitSettlementResponse", "mandateReferenceDetails": "MandateReferenceDetails", "redirectionData": "RedirectForm", "rawConnectorStatus": "RawConnectorStatus", "capturedMoney": "Money", "capturableMoney": "Money", "authorizedMoney": "Money" },
  RecurringPaymentServiceRevokeResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  PaymentMethodAuthenticationServicePreAuthenticateRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "browserInfo": "BrowserInformation", "state": "ConnectorState" },
  PaymentMethodAuthenticationServicePreAuthenticateResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "redirectionData": "RedirectForm", "state": "ConnectorState", "authenticationData": "AuthenticationData" },
  PaymentMethodAuthenticationServiceAuthenticateRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "authenticationData": "AuthenticationData", "browserInfo": "BrowserInformation", "state": "ConnectorState", "redirectionResponse": "RedirectionResponse", "domainData": "DomainData", "customerAcceptance": "CustomerAcceptance", "billingDescriptor": "BillingDescriptor", "l2L3Data": "L2L3Data", "acquirerDetails": "AcquirerDetails", "merchantDetails": "MerchantDetails", "sdkInformation": "ThreeDsSdkInformation" },
  PaymentMethodAuthenticationServiceAuthenticateResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "redirectionData": "RedirectForm", "authenticationData": "AuthenticationData", "state": "ConnectorState", "rawConnectorStatus": "RawConnectorStatus", "mandateReferenceDetails": "MandateReferenceDetails" },
  PaymentMethodAuthenticationServicePostAuthenticateRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "authenticationData": "AuthenticationData", "browserInfo": "BrowserInformation", "state": "ConnectorState", "redirectionResponse": "RedirectionResponse" },
  PaymentMethodAuthenticationServicePostAuthenticateResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "redirectionData": "RedirectForm", "authenticationData": "AuthenticationData", "state": "ConnectorState", "rawConnectorStatus": "RawConnectorStatus" },
  PaymentServiceIncrementalAuthorizationRequest: { "amount": "Money", "state": "ConnectorState", "additionalAmount": "Money", "paymentMethod": "PaymentMethod" },
  PaymentServiceIncrementalAuthorizationResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "state": "ConnectorState" },
  PaymentServiceVerifyRedirectResponseRequest: { "requestDetails": "RequestDetails", "redirectResponseSecrets": "RedirectResponseSecrets" },
  PaymentServiceVerifyRedirectResponseResponse: { "responseAmount": "Money", "error": "ErrorInfo" },
  RefundServiceGetRequest: { "browserInfo": "BrowserInformation", "state": "ConnectorState", "refundAmount": "Money", "splitRefunds": "SplitRefundsDetails" },
  PaymentMethodServiceTokenizeRequest: { "amount": "Money", "paymentMethod": "PaymentMethod", "customer": "Customer", "address": "PaymentAddress", "state": "ConnectorState", "splitPayments": "SplitPaymentsDetails", "customerAcceptance": "CustomerAcceptance", "setupMandateDetails": "SetupMandateDetails", "browserInfo": "BrowserInformation", "integritySpecifications": "IntegritySpecifications" },
  PaymentMethodServiceTokenizeResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "state": "ConnectorState" },
  PaymentMethodServiceCreateRequest: { "customer": "Customer", "state": "ConnectorState" },
  PaymentMethodServiceCreateResponse: { "paymentMethodDetails": "PaymentMethodDetails", "customer": "Customer", "address": "Address", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  PaymentMethodServiceGetRequest: { "customer": "Customer", "state": "ConnectorState" },
  PaymentMethodServiceGetResponse: { "paymentMethodDetails": "PaymentMethodDetails", "customer": "Customer", "address": "Address", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  PaymentMethodServiceGetAccountDetailsResponse: { "paymentMethodDetails": "PaymentMethodDetails", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  PaymentMethodServiceRefreshRequest: { "paymentMethod": "PaymentMethod" },
  PaymentMethodServiceRefreshResponse: { "result": "RefreshResult", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  RefreshResult: { "card": "CardRefreshResult" },
  CardRefreshResult: { "card": "CardDetailsWithNoCvc" },
  PaymentMethodDetails: { "wallet": "WalletDetails", "bankAccount": "BankAccountDetails" },
  WalletDetails: { "items": "WalletItem" },
  WalletItem: { "availableBalance": "Money" },
  BankAccountDetails: { "accounts": "BankAccount" },
  BankAccount: { "balance": "Money", "availableBalance": "Money", "ach": "BankAccountDetailsAch", "bacs": "BankAccountDetailsBacs", "sepa": "BankAccountDetailsSepa" },
  PaymentMethodServiceRechargeRequest: { "amount": "Money", "state": "ConnectorState" },
  PaymentMethodServiceRechargeResponse: { "paymentMethodDetails": "PaymentMethodDetails", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  CustomerServiceCreateRequest: { "address": "PaymentAddress", "splitPayments": "SplitPaymentsDetails" },
  CustomerServiceCreateResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  CustomerServiceGetResponse: { "customer": "Customer", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  CustomerServiceUpdateRequest: { "address": "PaymentAddress" },
  CustomerServiceUpdateResponse: { "customer": "Customer", "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  CustomerServiceDeleteResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  JpmorganConfig: { "merchantId": "MerchantIdEntry" },
  PaysafePaymentMethodDetails: { "card": "CardEntry", "ach": "AchEntry", "applePay": "ApplePayEntry", "interac": "InteracEntry", "skrill": "SkrillEntry", "paySafeCard": "PaySafeCardEntry", "neteller": "NetellerEntry" },
  CardEntry: { "value": "PaysafeCardAccountId" },
  AchEntry: { "value": "PaysafeAchAccountId" },
  ApplePayEntry: { "value": "PaysafeApplePayAccountId" },
  InteracEntry: { "value": "PaysafeInteracAccountId" },
  SkrillEntry: { "value": "PaysafeRedirectAccountId" },
  PaySafeCardEntry: { "value": "PaysafeRedirectAccountId" },
  NetellerEntry: { "value": "PaysafeRedirectAccountId" },
  PaysafeConfig: { "accountId": "PaysafePaymentMethodDetails" },
  WorldpayvantivConfig: { "merchantIdByCurrency": "MerchantIdByCurrencyEntry" },
  CashtocodeConfig: { "authKeyMap": "AuthKeyMapEntry" },
  AuthKeyMapEntry: { "value": "PayloadCurrencyAuthData" },
  PayloadConfig: { "authKeyMap": "AuthKeyMapEntry" },
  RapidconnectConfig: { "ecommerce": "RapidconnectEcommerceConfig", "moto": "RapidconnectMotoConfig" },
  ConnectorSpecificConfig: {  "adyen": "AdyenConfig", "airwallex": "AirwallexConfig", "bambora": "BamboraConfig", "bankofamerica": "BankOfAmericaConfig", "billwerk": "BillwerkConfig", "bluesnap": "BluesnapConfig", "braintree": "BraintreeConfig", "cashtocode": "CashtocodeConfig", "cryptopay": "CryptopayConfig", "cybersource": "CybersourceConfig", "datatrans": "DatatransConfig", "dlocal": "DlocalConfig", "elavon": "ElavonConfig", "fiserv": "FiservConfig", "fiservemea": "FiservemeaConfig", "forte": "ForteConfig", "getnet": "GetnetConfig", "globalpay": "GlobalpayConfig", "hipay": "HipayConfig", "helcim": "HelcimConfig", "iatapay": "IatapayConfig", "jpmorgan": "JpmorganConfig", "mifinity": "MifinityConfig", "mollie": "MollieConfig", "multisafepay": "MultisafepayConfig", "nexinets": "NexinetsConfig", "nexixpay": "NexixpayConfig", "nmi": "NmiConfig", "noon": "NoonConfig", "novalnet": "NovalnetConfig", "nuvei": "NuveiConfig", "paybox": "PayboxConfig", "payme": "PaymeConfig", "payu": "PayuConfig", "powertranz": "PowertranzConfig", "rapyd": "RapydConfig", "redsys": "RedsysConfig", "shift4": "Shift4Config", "stax": "StaxConfig", "stripe": "StripeConfig", "trustpay": "TrustpayConfig", "tsys": "TsysConfig", "volt": "VoltConfig", "wellsfargo": "WellsfargoConfig", "worldpay": "WorldpayConfig", "worldpayvantiv": "WorldpayvantivConfig", "xendit": "XenditConfig", "phonepe": "PhonepeConfig", "cashfree": "CashfreeConfig", "paytm": "PaytmConfig", "calida": "CalidaConfig", "payload": "PayloadConfig", "authipay": "AuthipayConfig", "silverflow": "SilverflowConfig", "celero": "CeleroConfig", "trustpayments": "TrustpaymentsConfig", "paysafe": "PaysafeConfig", "barclaycard": "BarclaycardConfig", "worldpayxml": "WorldpayxmlConfig", "revolut": "RevolutConfig", "loonio": "LoonioConfig", "gigadat": "GigadatConfig", "hyperpg": "HyperpgConfig", "zift": "ZiftConfig", "screenstream": "ScreenstreamConfig", "ebanx": "EbanxConfig", "fiuu": "FiuuConfig", "globepay": "GlobepayConfig", "coinbase": "CoinbaseConfig", "coingate": "CoingateConfig", "revolv3": "Revolv3Config", "authorizedotnet": "AuthorizedotnetConfig", "peachpayments": "PeachpaymentsConfig", "paypal": "PaypalConfig", "truelayer": "TruelayerConfig", "fiservcommercehub": "FiservcommercehubConfig", "itaubank": "ItaubankConfig", "ppro": "PproConfig", "trustly": "TrustlyConfig", "absaSanlam": "AbsaSanlamConfig", "pinelabsOnline": "PinelabsOnlineConfig", "imerchantsolutions": "ImerchantsolutionsConfig", "axisbank": "AxisbankConfig", "easebuzz": "EasebuzzConfig", "twocTwopPaco": "TwocTwopPacoConfig", "bamboraapac": "BamboraapacConfig", "placetopay": "PlacetopayConfig", "finix": "FinixConfig", "aci": "AciConfig", "interpayments": "InterpaymentsConfig", "juspay": "JuspayConfig", "tamara": "TamaraConfig", "payconex": "PayconexConfig", "qwikcilver": "QwikcilverConfig", "checkout": "CheckoutConfig", "hyperswitch": "HyperswitchConfig", "tsysTransit": "TsysTransitConfig", "kount": "KountConfig", "affirm": "AffirmConfig", "flywire": "FlywireConfig", "glomopay": "GlomopayConfig", "givepayments": "GivepaymentsConfig", "tesouro": "TesouroConfig", "deutschebank": "DeutschebankConfig", "plaid": "PlaidConfig", "santander": "SantanderConfig", "maya": "MayaConfig", "grabpay": "GrabpayConfig", "boost": "BoostConfig", "citigate": "CitigateConfig", "moneris": "MonerisConfig", "ilixium": "IlixiumConfig", "worldpayraft": "WorldpayraftConfig", "gotymeSanlam": "GotymeSanlamConfig", "saferpay": "SaferpayConfig", "jpmorganOrbital": "JpmorganOrbitalConfig", "travelhub": "TravelhubConfig", "paynearme": "PaynearmeConfig", "eron": "EronConfig", "paydotcom": "PaydotcomConfig", "nsure": "NsureConfig", "globalpaymentsHeartland": "GlobalpaymentsHeartlandConfig", "payhere": "PayhereConfig", "etisalat": "EtisalatConfig", "merchante": "MerchanteConfig", "elavonPg": "ElavonPgConfig", "globalpaymentsRealex": "GlobalpaymentsRealexConfig", "ecommpay": "EcommpayConfig", "clearsaleBr": "ClearsaleBrConfig", "betterpayment": "BetterpaymentConfig", "reddot": "ReddotConfig", "payhound": "PayhoundConfig", "revpay": "RevpayConfig", "netcetera": "NetceteraConfig", "kgp": "KgpConfig", "fire": "FireConfig", "ipay": "IpayConfig", "asiapay": "AsiapayConfig", "pingpong": "PingpongConfig", "rapidconnect": "RapidconnectConfig"  },
  PaymentServiceTokenAuthorizeRequest: { "amount": "Money", "customer": "Customer", "address": "PaymentAddress", "browserInfo": "BrowserInformation", "state": "ConnectorState", "billingDescriptor": "BillingDescriptor", "l2L3Data": "L2L3Data", "customerAcceptance": "CustomerAcceptance", "integritySpecifications": "IntegritySpecifications" },
  PaymentServiceTokenSetupRecurringRequest: { "amount": "Money", "customer": "Customer", "address": "PaymentAddress", "state": "ConnectorState", "customerAcceptance": "CustomerAcceptance", "setupMandateDetails": "SetupMandateDetails", "billingDescriptor": "BillingDescriptor" },
  PaymentServiceProxyAuthorizeRequest: { "amount": "Money", "cardProxy": "ProxyCardDetails", "customer": "Customer", "address": "PaymentAddress", "authenticationData": "AuthenticationData", "browserInfo": "BrowserInformation", "state": "ConnectorState", "setupMandateDetails": "SetupMandateDetails", "billingDescriptor": "BillingDescriptor", "redirectionResponse": "RedirectionResponse", "l2L3Data": "L2L3Data", "customerAcceptance": "CustomerAcceptance", "domainData": "DomainData", "integritySpecifications": "IntegritySpecifications" },
  PaymentServiceProxySetupRecurringRequest: { "amount": "Money", "cardProxy": "ProxyCardDetails", "customer": "Customer", "address": "PaymentAddress", "state": "ConnectorState", "setupMandateDetails": "SetupMandateDetails", "customerAcceptance": "CustomerAcceptance", "authenticationData": "AuthenticationData", "browserInfo": "BrowserInformation" },
  SplitRefundsDetails: { "stripeSplitRefund": "StripeSplitRefundData", "adyenSplitRefund": "AdyenSplitData" },
  StripeSplitRefundData: { "options": "ChargeRefundsOptions" },
  ChargeRefundsOptions: { "destination": "DestinationChargeRefund", "direct": "DirectChargeRefund" },
  AdyenSplitData: { "splitItems": "AdyenSplitItem" },
  SplitPaymentsDetails: { "stripeSplitPayment": "StripeSplitPaymentData", "adyenSplitPayment": "AdyenSplitData" },
  PaymentMethodServiceEligibilityRequest: { "amount": "Money", "customer": "Customer", "address": "PaymentAddress", "orderDetails": "OrderDetailsWithAmount", "state": "ConnectorState" },
  PaymentMethodEligibilityResult: { "errorInfo": "ErrorInfo", "paymentMethodDetails": "PaymentMethodDetails" },
  PaymentMethodServiceEligibilityResponse: { "errorInfo": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry", "paymentMethodDetails": "PaymentMethodDetails", "results": "PaymentMethodEligibilityResult" },
  ConnectorSplitResponseData: { "stripeSplitResponse": "StripeSplitResponseData", "adyenSplitResponse": "AdyenSplitData" },
  SplitSettlement: { "marketplaceSplitDetails": "SplitSettlementMarketplace", "vendorSplitDetails": "SplitSettlementVendor" },
  SplitSettlementMarketplace: { "amount": "Money" },
  SplitSettlementVendor: { "amount": "Money", "merchantCommission": "Money" },
  SplitSettlementRefund: { "marketplaceSplitDetails": "SplitSettlementRefundMarketplace", "vendorSplitDetails": "SplitSettlementRefundVendor" },
  SplitSettlementRefundMarketplace: { "refundAmount": "Money" },
  SplitSettlementRefundVendor: { "refundAmount": "Money", "merchantCommission": "Money" },
  SplitSettlementResponse: { "marketplaceSplitDetails": "SplitSettlementResponseMarketplace", "vendorSplitDetails": "SplitSettlementResponseVendor" },
  SplitSettlementResponseMarketplace: { "amount": "Money", "refundedAmount": "Money", "totalSettlementAmount": "Money" },
  SplitSettlementResponseVendor: { "amount": "Money", "merchantCommission": "Money", "refundedAmount": "Money", "totalSettlementAmount": "Money" },
  AdditionalConnectorDetails: { "checkout": "CheckoutAdditionalInformation", "worldpayxml": "WorldpayxmlAdditionalInformation", "stripe": "StripeAdditionalInformation" },
  FrmServicePreRiskCheckRequest: { "amount": "Money", "customerInfo": "Customer", "paymentMethod": "PaymentMethod", "browserInfo": "BrowserInformation", "orderDetails": "OrderDetailsWithAmount", "address": "PaymentAddress", "state": "ConnectorState", "mandateDetails": "MandateAmountData", "merchantDetails": "MerchantDetails", "billingDocumentData": "CustomerDocumentDetails", "shippingDocumentData": "CustomerDocumentDetails", "domainData": "DomainData", "installmentDetails": "InstallmentDetails" },
  FrmServicePreRiskCheckResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  FrmServicePostRiskCheckRequest: { "amount": "Money", "customerInfo": "Customer", "paymentMethod": "PaymentMethod", "orderDetails": "OrderDetailsWithAmount", "state": "ConnectorState", "address": "PaymentAddress", "billingDocumentData": "CustomerDocumentDetails", "shippingDocumentData": "CustomerDocumentDetails", "browserInfo": "BrowserInformation", "domainData": "DomainData", "installmentDetails": "InstallmentDetails" },
  FrmServicePostRiskCheckResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  CompositeFrmPreRiskCheckRequest: { "amount": "Money", "customerInfo": "Customer", "paymentMethod": "PaymentMethod", "browserInfo": "BrowserInformation", "orderDetails": "OrderDetailsWithAmount", "address": "PaymentAddress", "state": "ConnectorState", "mandateDetails": "MandateAmountData", "merchantDetails": "MerchantDetails", "billingDocumentData": "CustomerDocumentDetails", "shippingDocumentData": "CustomerDocumentDetails", "domainData": "DomainData", "installmentDetails": "InstallmentDetails" },
  CompositeFrmPostRiskCheckRequest: { "amount": "Money", "customerInfo": "Customer", "paymentMethod": "PaymentMethod", "orderDetails": "OrderDetailsWithAmount", "state": "ConnectorState", "address": "PaymentAddress", "billingDocumentData": "CustomerDocumentDetails", "shippingDocumentData": "CustomerDocumentDetails", "browserInfo": "BrowserInformation", "domainData": "DomainData", "installmentDetails": "InstallmentDetails" },
  CompositeFrmPreRiskCheckResponse: { "preRiskCheckResponse": "FrmServicePreRiskCheckResponse", "accessTokenResponse": "MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse" },
  CompositeFrmPostRiskCheckResponse: { "postRiskCheckResponse": "FrmServicePostRiskCheckResponse", "accessTokenResponse": "MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse" },
  PayoutAddress: { "shippingAddress": "Address", "billingAddress": "Address" },
  GiftCardPayoutData: { "paysafeCard": "PaysafeCardData" },
  PayoutMethod: { "card": "CardPayout", "ach": "AchBankTransferPayout", "bacs": "BacsBankTransferPayout", "sepa": "SepaBankTransferPayout", "pix": "PixBankTransferPayout", "applePayDecrypt": "ApplePayDecrypt", "paypal": "Paypal", "venmo": "Venmo", "interac": "InteracPayout", "openBankingUk": "OpenBankingUkPayout", "passthrough": "Passthrough", "pixKey": "PixKeyBankTransferPayout", "pixEmv": "PixEmvBankTransferPayout", "openBanking": "OpenBankingPayout", "trustly": "TrustlyBankTransferPayout", "payshap": "PayshapBankTransferPayout", "payshapProxy": "PayshapProxyBankTransferPayout", "ted": "TedBankTransferPayout", "mifinity": "Mifinity", "cardProxy": "CardProxyPayout", "googlePayDecrypt": "GooglePayDecrypt", "giftCard": "GiftCardPayoutData", "tes": "TesBankTransferPayout" },
  SourceBankData: { "ach": "AchBankTransferPayout", "bacs": "BacsBankTransferPayout", "sepa": "SepaBankTransferPayout", "pix": "PixBankTransferPayout", "pixKey": "PixKeyBankTransferPayout", "pixEmv": "PixEmvBankTransferPayout", "payshap": "PayshapBankTransferPayout", "payshapProxy": "PayshapProxyBankTransferPayout", "trustly": "TrustlyBankTransferPayout", "ted": "TedBankTransferPayout", "tes": "TesBankTransferPayout" },
  PayoutServiceCreateRequest: { "address": "PayoutAddress", "payoutMethodData": "PayoutMethod", "amount": "Money", "customer": "Customer", "browserInfo": "BrowserInformation", "sourceBankData": "SourceBankData" },
  PayoutServiceCreateResponse: { "error": "ErrorInfo" },
  PayoutServiceTransferRequest: { "address": "PayoutAddress", "payoutMethodData": "PayoutMethod", "amount": "Money", "customer": "Customer", "browserInfo": "BrowserInformation", "sourceBankData": "SourceBankData", "billingDescriptor": "BillingDescriptor", "vendorAccountDetails": "PayoutVendorAccountDetails" },
  PayoutServiceTransferResponse: { "error": "ErrorInfo" },
  PayoutServiceStageRequest: { "address": "PayoutAddress", "amount": "Money", "customer": "Customer", "browserInfo": "BrowserInformation", "payoutMethodData": "PayoutMethod" },
  PayoutServiceStageResponse: { "error": "ErrorInfo" },
  PayoutServiceGetRequest: { "sourceBankData": "SourceBankData", "customer": "Customer" },
  PayoutServiceGetResponse: { "error": "ErrorInfo" },
  PayoutServiceVoidRequest: { "address": "PayoutAddress" },
  PayoutServiceVoidResponse: { "error": "ErrorInfo" },
  PayoutServiceCreateLinkRequest: { "address": "PayoutAddress", "payoutMethodData": "PayoutMethod", "amount": "Money", "customer": "Customer", "browserInfo": "BrowserInformation", "sourceBankData": "SourceBankData" },
  PayoutServiceCreateLinkResponse: { "error": "ErrorInfo" },
  PayoutServiceCreateRecipientRequest: { "address": "PayoutAddress", "payoutMethodData": "PayoutMethod", "amount": "Money", "customer": "Customer", "vendorAccountDetails": "PayoutVendorAccountDetails", "senderDetails": "SenderDetails" },
  PayoutVendorAccountDetails: { "vendorDetails": "VendorDetails", "individualDetails": "IndividualDetails" },
  VendorDetails: { "address": "Address" },
  IndividualDetails: { "address": "Address" },
  PayoutServiceCreateRecipientResponse: { "error": "ErrorInfo" },
  PayoutServiceEnrollDisburseAccountRequest: { "address": "PayoutAddress", "payoutMethodData": "PayoutMethod", "amount": "Money", "customer": "Customer", "vendorAccountDetails": "PayoutVendorAccountDetails" },
  PayoutServiceEnrollDisburseAccountResponse: { "error": "ErrorInfo" },
  PayoutMethodEligibilityRequest: { "payoutMethodData": "PayoutMethod", "amount": "Money", "address": "PayoutAddress", "customer": "Customer", "sourceBankData": "SourceBankData" },
  PayoutMethodEligibilityResponse: { "error": "ErrorInfo" },
  EventReference: { "payment": "PaymentEventReference", "refund": "RefundEventReference", "dispute": "DisputeEventReference", "mandate": "MandateEventReference", "payout": "PayoutEventReference" },
  EventServiceParseRequest: { "requestDetails": "RequestDetails" },
  EventServiceParseResponse: { "reference": "EventReference" },
  EventContext: { "payment": "PaymentEventContext", "refund": "RefundEventContext", "dispute": "DisputeEventContext", "mandate": "MandateEventContext", "payout": "PayoutEventContext" },
  EventServiceHandleRequest: { "requestDetails": "RequestDetails", "webhookSecrets": "WebhookSecrets", "accessToken": "AccessToken", "eventContext": "EventContext" },
  EventAckResponse: { "headers": "HeadersEntry" },
  EventContent: { "paymentsResponse": "PaymentServiceGetResponse", "refundsResponse": "RefundResponse", "disputesResponse": "DisputeResponse", "payoutsResponse": "PayoutServiceGetResponse" },
  EventServiceHandleResponse: { "eventContent": "EventContent", "eventAckResponse": "EventAckResponse" },
  ConnectorConfig: { "connectorConfig": "ConnectorSpecificConfig", "options": "SdkOptions" },
  RequestConfig: { "http": "HttpConfig", "vault": "VaultOptions" },
  HttpConfig: { "proxy": "ProxyOptions", "caCert": "CaCert" },
  FfiOptions: { "connectorConfig": "ConnectorSpecificConfig" },
  FfiConnectorHttpRequest: { "headers": "HeadersEntry" },
  FfiConnectorHttpResponse: { "headers": "HeadersEntry" },
  ConnectorError: { "errorInfo": "ErrorInfo" },
  FfiResult: { "httpRequest": "FfiConnectorHttpRequest", "httpResponse": "FfiConnectorHttpResponse", "integrationError": "IntegrationError", "connectorError": "ConnectorError" },
  SurchargeServiceCalculateRequest: { "amount": "Money" },
  SurchargeServiceCalculateResponse: { "surchargeAmount": "Money", "error": "ErrorInfo" },
  SurchargeServiceSurchargeRefundInitRequest: { "amount": "Money" },
  SurchargeServiceSurchargeRefundInitResponse: { "refundAmount": "Money", "originalTransactionFee": "Money", "previouslyRefundedTransactionFees": "Money", "error": "ErrorInfo" },
  SurchargeServiceSurchargeRefundCompleteResponse: { "error": "ErrorInfo" },
  DisputeServiceSubmitEvidenceRequest: { "evidenceDocuments": "EvidenceDocument", "billingAddress": "Address", "shippingAddress": "Address" },
  DisputeServiceSubmitEvidenceResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  DisputeServiceDefendResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
  DisputeServiceAcceptResponse: { "error": "ErrorInfo", "responseHeaders": "ResponseHeadersEntry" },
};

function _wrapSecretStrings(obj: unknown, msgName: string): unknown {
  if (typeof obj !== "object" || obj === null) return obj;
  if (Array.isArray(obj)) return (obj as unknown[]).map(item => _wrapSecretStrings(item, msgName));

  const secretSet = new Set(_SECRET_STRING_FIELDS[msgName] ?? []);
  const fieldTypes = _MSG_FIELD_TYPES[msgName] ?? {};
  const result: Record<string, unknown> = {};

  for (const [k, v] of Object.entries(obj as Record<string, unknown>)) {
    if (secretSet.has(k) && typeof v === "string") {
      result[k] = { value: v };
    } else if (typeof v === "string") {
      const nestedType = fieldTypes[k];
      if (nestedType) {
        const nestedSecrets = _SECRET_STRING_FIELDS[nestedType];
        if (nestedSecrets && nestedSecrets.length === 1) {
          result[k] = { [nestedSecrets[0]]: { value: v } };
        } else {
          result[k] = v;
        }
      } else {
        result[k] = v;
      }
    } else if (typeof v === "object" && v !== null && !Array.isArray(v)) {
      const nestedType = fieldTypes[k];
      result[k] = nestedType ? _wrapSecretStrings(v, nestedType) : v;
    } else {
      result[k] = v;
    }
  }
  return result;
}

// ── Dispatch helper ───────────────────────────────────────────────────────────

function callGrpc(ffi: GrpcFfi, config: GrpcConfig, method: string, req: any, ReqType: any, ResType: any): unknown {
  const configBuf = Buffer.from(JSON.stringify(config));
  const normalized = _wrapSecretStrings(req, (ReqType as any).name as string);
  const reqBuf = Buffer.from(ReqType.encode(ReqType.create(normalized)).finish());
  const outLen = [0];

  const ptr = ffi.call(method, configBuf, configBuf.length, reqBuf, reqBuf.length, outLen);
  const len = outLen[0];
  const rawBytes = Buffer.from(koffi.decode(ptr, "uint8", len) as Uint8Array);
  ffi.free(ptr, len);

  if (rawBytes[0] === 1) {
    throw new Error(`gRPC error (${method}): ${rawBytes.slice(1).toString("utf-8")}`);
  }

  return ResType.decode(rawBytes.slice(1));
}

// ── Sub-clients (one per proto service) ──────────────────────────────────────

// CustomerService
export class GrpcCustomerClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** CustomerService.Create — Create customer record in the payment processor system. Stores customer details for future payment operations without re-sending personal information. */
  async customerCreate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "customer/customer_create",
      req, types.CustomerServiceCreateRequest, types.CustomerServiceCreateResponse);
  }
  /** CustomerService.Get — Retrieves customer details from the payment processor. Callers typically use this before Create to implement get-or-create semantics for connectors that reject duplicates (e.g. Glomopay). */
  async customerGet(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "customer/customer_get",
      req, types.CustomerServiceGetRequest, types.CustomerServiceGetResponse);
  }
}

// DisputeService
export class GrpcDisputeClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** DisputeService.SubmitEvidence — Upload evidence to dispute customer chargeback. Provides documentation like receipts and delivery proof to contest fraudulent transaction claims. */
  async submitEvidence(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "dispute/submit_evidence",
      req, types.DisputeServiceSubmitEvidenceRequest, types.DisputeServiceSubmitEvidenceResponse);
  }
  /** DisputeService.Get — Retrieve dispute status and evidence submission state. Tracks dispute progress through bank review process for informed decision-making. */
  async disputeGet(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "dispute/dispute_get",
      req, types.DisputeServiceGetRequest, types.DisputeResponse);
  }
  /** DisputeService.Defend — Submit defense with reason code for dispute. Presents formal argument against customer's chargeback claim with supporting documentation. */
  async defend(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "dispute/defend",
      req, types.DisputeServiceDefendRequest, types.DisputeServiceDefendResponse);
  }
  /** DisputeService.Accept — Concede dispute and accepts chargeback loss. Acknowledges liability and stops dispute defense process when evidence is insufficient. */
  async accept(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "dispute/accept",
      req, types.DisputeServiceAcceptRequest, types.DisputeServiceAcceptResponse);
  }
}

// EventService
export class GrpcEventClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** EventService.ParseEvent — Parse a raw webhook payload without credentials. Returns resource reference and event type — sufficient to resolve secrets or early-exit. */
  async parseEvent(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "event/parse_event",
      req, types.EventServiceParseRequest, types.EventServiceParseResponse);
  }
  /** EventService.HandleEvent — Verify webhook source and return a unified typed response. Response mirrors PaymentService.Get / RefundService.Get / DisputeService.Get. */
  async handleEvent(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "event/handle_event",
      req, types.EventServiceHandleRequest, types.EventServiceHandleResponse);
  }
  /** EventService.NotifyConnector — Notify connectors about events (payment succeeded, refund succeeded, refund failed). */
  async notifyConnector(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "event/notify_connector",
      req, types.NotifyConnectorRequest, types.NotifyConnectorResponse);
  }
}

// FraudAndRiskManagementService
export class GrpcFraudAndRiskManagementClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** FraudAndRiskManagementService.PreRiskCheck — Evaluate fraud risk before payment processing. Analyzes transaction details, customer behavior, and device fingerprints to determine if the payment should proceed, be rejected, or flagged for manual review. */
  async preRiskCheck(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "fraud_and_risk_management/pre_risk_check",
      req, types.FrmServicePreRiskCheckRequest, types.FrmServicePreRiskCheckResponse);
  }
  /** FraudAndRiskManagementService.PostRiskCheck — Evaluate fraud risk after payment processing. Analyzes payment outcomes and post-transaction signals to refine risk models and detect chargeback fraud. */
  async postRiskCheck(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "fraud_and_risk_management/post_risk_check",
      req, types.FrmServicePostRiskCheckRequest, types.FrmServicePostRiskCheckResponse);
  }
}

// MerchantAuthenticationService
export class GrpcMerchantAuthenticationClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** MerchantAuthenticationService.CreateServerAuthenticationToken — Generate short-lived connector authentication token. Provides secure credentials for connector API access without storing secrets client-side. */
  async createServerAuthenticationToken(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "merchant_authentication/create_server_authentication_token",
      req, types.MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest, types.MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse);
  }
  /** MerchantAuthenticationService.CreateServerSessionAuthenticationToken — Create a server-side session with the connector. Establishes session state for multi-step operations like 3DS verification or wallet authorization. */
  async createServerSessionAuthenticationToken(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "merchant_authentication/create_server_session_authentication_token",
      req, types.MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest, types.MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse);
  }
  /** MerchantAuthenticationService.CreateClientAuthenticationToken — Initialize client-facing SDK sessions for wallets, device fingerprinting, etc. Returns structured data the client SDK needs to render payment/verification UI. */
  async createClientAuthenticationToken(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "merchant_authentication/create_client_authentication_token",
      req, types.MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest, types.MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse);
  }
}

// PaymentMethodAuthenticationService
export class GrpcPaymentMethodAuthenticationClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** PaymentMethodAuthenticationService.PreAuthenticate — Initiate 3DS flow before payment authorization. Collects device data and prepares authentication context for frictionless or challenge-based verification. */
  async preAuthenticate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method_authentication/pre_authenticate",
      req, types.PaymentMethodAuthenticationServicePreAuthenticateRequest, types.PaymentMethodAuthenticationServicePreAuthenticateResponse);
  }
  /** PaymentMethodAuthenticationService.Authenticate — Execute 3DS challenge or frictionless verification. Authenticates customer via bank challenge or behind-the-scenes verification for fraud prevention. */
  async authenticate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method_authentication/authenticate",
      req, types.PaymentMethodAuthenticationServiceAuthenticateRequest, types.PaymentMethodAuthenticationServiceAuthenticateResponse);
  }
  /** PaymentMethodAuthenticationService.PostAuthenticate — Validate authentication results with the issuing bank. Processes bank's authentication decision to determine if payment can proceed. */
  async postAuthenticate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method_authentication/post_authenticate",
      req, types.PaymentMethodAuthenticationServicePostAuthenticateRequest, types.PaymentMethodAuthenticationServicePostAuthenticateResponse);
  }
}

// PaymentMethodService
export class GrpcPaymentMethodClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** PaymentMethodService.Tokenize — Tokenize payment method for secure storage. Replaces raw card details with secure token for one-click payments and recurring billing. */
  async tokenize(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/tokenize",
      req, types.PaymentMethodServiceTokenizeRequest, types.PaymentMethodServiceTokenizeResponse);
  }
  /** PaymentMethodService.Create — Create payment method at connector. Establishes a new payment method and returns connector-specific details. */
  async create(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/create",
      req, types.PaymentMethodServiceCreateRequest, types.PaymentMethodServiceCreateResponse);
  }
  /** PaymentMethodService.Get — Retrieve payment instrument details and credentials from the payment processor. */
  async paymentMethodGet(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/payment_method_get",
      req, types.PaymentMethodServiceGetRequest, types.PaymentMethodServiceGetResponse);
  }
  /** PaymentMethodService.GetAccountDetails — Retrieve provider-reported details of the account associated with a payment method, such as registered names and contact details. Does not verify ownership. */
  async getAccountDetails(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/get_account_details",
      req, types.PaymentMethodServiceGetAccountDetailsRequest, types.PaymentMethodServiceGetAccountDetailsResponse);
  }
  /** PaymentMethodService.Refresh — Refresh a payment method the caller already holds in full. The request carries the instrument itself, not a reference to it: use Refresh when you own the complete payment method details and the provider exposes an endpoint that evaluates them. */
  async refresh(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/refresh",
      req, types.PaymentMethodServiceRefreshRequest, types.PaymentMethodServiceRefreshResponse);
  }
  /** PaymentMethodService.Recharge — Recharge a payment method (wallet, gift card, prepaid card) with funds. */
  async recharge(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/recharge",
      req, types.PaymentMethodServiceRechargeRequest, types.PaymentMethodServiceRechargeResponse);
  }
  /** PaymentMethodService.Eligibility — Check if the payment method is eligible for the transaction (e.g. BNPL pre-checkout check) */
  async eligibility(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment_method/eligibility",
      req, types.PaymentMethodServiceEligibilityRequest, types.PaymentMethodServiceEligibilityResponse);
  }
}

// PaymentService
export class GrpcPaymentClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** PaymentService.Authorize — Authorize a payment amount on a payment method. This reserves funds without capturing them, essential for verifying availability before finalizing. */
  async authorize(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/authorize",
      req, types.PaymentServiceAuthorizeRequest, types.PaymentServiceAuthorizeResponse);
  }
  /** PaymentService.Get — Retrieve current payment status from the payment processor. Enables synchronization between your system and payment processors for accurate state tracking. */
  async get(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/get",
      req, types.PaymentServiceGetRequest, types.PaymentServiceGetResponse);
  }
  /** PaymentService.Void — Cancel an authorized payment that has not been captured. Releases held funds back to the customer's payment method when a transaction cannot be completed. */
  async void(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/void",
      req, types.PaymentServiceVoidRequest, types.PaymentServiceVoidResponse);
  }
  /** PaymentService.Reverse — Reverse a captured payment in full. Initiates a complete refund when you need to cancel a settled transaction rather than just an authorization. */
  async reverse(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/reverse",
      req, types.PaymentServiceReverseRequest, types.PaymentServiceReverseResponse);
  }
  /** PaymentService.Capture — Finalize an authorized payment by transferring funds. Captures the authorized amount to complete the transaction and move funds to your merchant account. */
  async capture(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/capture",
      req, types.PaymentServiceCaptureRequest, types.PaymentServiceCaptureResponse);
  }
  /** PaymentService.CreateOrder — Create a payment order for later processing. Establishes a transaction context that can be authorized or captured in subsequent API calls. */
  async createOrder(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/create_order",
      req, types.PaymentServiceCreateOrderRequest, types.PaymentServiceCreateOrderResponse);
  }
  /** PaymentService.Refund — Process a partial or full refund for a captured payment. Returns funds to the customer when goods are returned or services are cancelled. */
  async refund(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/refund",
      req, types.PaymentServiceRefundRequest, types.RefundResponse);
  }
  /** PaymentService.IncrementalAuthorization — Increase the authorized amount for an existing payment. Enables you to capture additional funds when the transaction amount changes after initial authorization. */
  async incrementalAuthorization(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/incremental_authorization",
      req, types.PaymentServiceIncrementalAuthorizationRequest, types.PaymentServiceIncrementalAuthorizationResponse);
  }
  /** PaymentService.VerifyRedirectResponse — Verify and process redirect responses from 3D Secure or other external flows. Validates authentication results and updates payment state accordingly. */
  async verifyRedirectResponse(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/verify_redirect_response",
      req, types.PaymentServiceVerifyRedirectResponseRequest, types.PaymentServiceVerifyRedirectResponseResponse);
  }
  /** PaymentService.SetupRecurring — Configure a payment method for recurring billing. Sets up the mandate and payment details needed for future automated charges. */
  async setupRecurring(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/setup_recurring",
      req, types.PaymentServiceSetupRecurringRequest, types.PaymentServiceSetupRecurringResponse);
  }
  /** PaymentService.TokenAuthorize — Authorize using a connector-issued payment method token. */
  async tokenAuthorize(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/token_authorize",
      req, types.PaymentServiceTokenAuthorizeRequest, types.PaymentServiceAuthorizeResponse);
  }
  /** PaymentService.TokenSetupRecurring — Setup a recurring mandate using a connector token. */
  async tokenSetupRecurring(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/token_setup_recurring",
      req, types.PaymentServiceTokenSetupRecurringRequest, types.PaymentServiceSetupRecurringResponse);
  }
  /** PaymentService.ProxyAuthorize — Authorize using vault-aliased card data. Proxy substitutes before connector. */
  async proxyAuthorize(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/proxy_authorize",
      req, types.PaymentServiceProxyAuthorizeRequest, types.PaymentServiceAuthorizeResponse);
  }
  /** PaymentService.ProxySetupRecurring — Setup recurring mandate using vault-aliased card data. */
  async proxySetupRecurring(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payment/proxy_setup_recurring",
      req, types.PaymentServiceProxySetupRecurringRequest, types.PaymentServiceSetupRecurringResponse);
  }
}

// PayoutService
export class GrpcPayoutClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** PayoutService.Create — Creates a payout. */
  async payoutCreate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/payout_create",
      req, types.PayoutServiceCreateRequest, types.PayoutServiceCreateResponse);
  }
  /** PayoutService.Transfer — Creates a payout fund transfer. */
  async transfer(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/transfer",
      req, types.PayoutServiceTransferRequest, types.PayoutServiceTransferResponse);
  }
  /** PayoutService.Get — Retrieve payout details. */
  async payoutGet(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/payout_get",
      req, types.PayoutServiceGetRequest, types.PayoutServiceGetResponse);
  }
  /** PayoutService.Void — Void a payout. */
  async payoutVoid(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/payout_void",
      req, types.PayoutServiceVoidRequest, types.PayoutServiceVoidResponse);
  }
  /** PayoutService.Stage — Stage the payout. */
  async stage(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/stage",
      req, types.PayoutServiceStageRequest, types.PayoutServiceStageResponse);
  }
  /** PayoutService.CreateLink — Creates a link between the recipient and the payout. */
  async createLink(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/create_link",
      req, types.PayoutServiceCreateLinkRequest, types.PayoutServiceCreateLinkResponse);
  }
  /** PayoutService.CreateRecipient — Create payout recipient. */
  async createRecipient(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/create_recipient",
      req, types.PayoutServiceCreateRecipientRequest, types.PayoutServiceCreateRecipientResponse);
  }
  /** PayoutService.EnrollDisburseAccount — Enroll disburse account. */
  async enrollDisburseAccount(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/enroll_disburse_account",
      req, types.PayoutServiceEnrollDisburseAccountRequest, types.PayoutServiceEnrollDisburseAccountResponse);
  }
  /** PayoutService.Eligibility — Check eligibility of a payout before initiating it (e.g. SEPA VoP / payee verification). */
  async payoutEligibility(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "payout/payout_eligibility",
      req, types.PayoutMethodEligibilityRequest, types.PayoutMethodEligibilityResponse);
  }
}

// RecurringPaymentService
export class GrpcRecurringPaymentClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** RecurringPaymentService.Charge — Charge using an existing stored recurring payment instruction. Processes repeat payments for subscriptions or recurring billing without collecting payment details. */
  async charge(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "recurring_payment/charge",
      req, types.RecurringPaymentServiceChargeRequest, types.RecurringPaymentServiceChargeResponse);
  }
  /** RecurringPaymentService.Revoke — Cancel an existing recurring payment mandate. Stops future automatic charges on customer's stored consent for subscription cancellations. */
  async revoke(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "recurring_payment/revoke",
      req, types.RecurringPaymentServiceRevokeRequest, types.RecurringPaymentServiceRevokeResponse);
  }
}

// RefundService
export class GrpcRefundClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** RefundService.Get — Retrieve refund status from the payment processor. Tracks refund progress through processor settlement for accurate customer communication. */
  async refundGet(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "refund/refund_get",
      req, types.RefundServiceGetRequest, types.RefundResponse);
  }
  /** RefundService.VoidPostRefund — Void/reverse a refund before processor settlement. */
  async voidPostRefund(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "refund/void_post_refund",
      req, types.RefundServiceVoidPostRefundRequest, types.RefundResponse);
  }
}

// SurchargeService
export class GrpcSurchargeClient {
  constructor(private ffi: GrpcFfi, private config: GrpcConfig) {}

  /** SurchargeService.Calculate — Calculate surcharge fees for a payment amount before processing. */
  async calculate(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "surcharge/calculate",
      req, types.SurchargeServiceCalculateRequest, types.SurchargeServiceCalculateResponse);
  }
  /** SurchargeService.SurchargeRefundInit — Initiate a full or partial surcharge refund. */
  async surchargeRefundInit(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "surcharge/surcharge_refund_init",
      req, types.SurchargeServiceSurchargeRefundInitRequest, types.SurchargeServiceSurchargeRefundInitResponse);
  }
  /** SurchargeService.SurchargeRefundComplete — Complete a previously initiated surcharge refund. */
  async surchargeRefundComplete(req: unknown): Promise<unknown> {
    return callGrpc(this.ffi, this.config, "surcharge/surcharge_refund_complete",
      req, types.SurchargeServiceSurchargeRefundCompleteRequest, types.SurchargeServiceSurchargeRefundCompleteResponse);
  }
}

// ── Top-level GrpcClient ──────────────────────────────────────────────────────

export class GrpcClient {
  public customer: GrpcCustomerClient;
  public dispute: GrpcDisputeClient;
  public event: GrpcEventClient;
  public fraudAndRiskManagement: GrpcFraudAndRiskManagementClient;
  public merchantAuthentication: GrpcMerchantAuthenticationClient;
  public paymentMethodAuthentication: GrpcPaymentMethodAuthenticationClient;
  public paymentMethod: GrpcPaymentMethodClient;
  public payment: GrpcPaymentClient;
  public payout: GrpcPayoutClient;
  public recurringPayment: GrpcRecurringPaymentClient;
  public refund: GrpcRefundClient;
  public surcharge: GrpcSurchargeClient;

  constructor(config: GrpcConfig, libPath?: string) {
    const ffi = loadGrpcFfi(libPath);
    this.customer = new GrpcCustomerClient(ffi, config);
    this.dispute = new GrpcDisputeClient(ffi, config);
    this.event = new GrpcEventClient(ffi, config);
    this.fraudAndRiskManagement = new GrpcFraudAndRiskManagementClient(ffi, config);
    this.merchantAuthentication = new GrpcMerchantAuthenticationClient(ffi, config);
    this.paymentMethodAuthentication = new GrpcPaymentMethodAuthenticationClient(ffi, config);
    this.paymentMethod = new GrpcPaymentMethodClient(ffi, config);
    this.payment = new GrpcPaymentClient(ffi, config);
    this.payout = new GrpcPayoutClient(ffi, config);
    this.recurringPayment = new GrpcRecurringPaymentClient(ffi, config);
    this.refund = new GrpcRefundClient(ffi, config);
    this.surcharge = new GrpcSurchargeClient(ffi, config);
  }
}
