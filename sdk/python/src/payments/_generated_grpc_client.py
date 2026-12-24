# AUTO-GENERATED — do not edit by hand.
# Source: services.proto  |  Regenerate: make generate  (or: python3 scripts/generators/code/generate.py --lang python)

from __future__ import annotations

import ctypes
import json
import os
import platform
import sys
from dataclasses import dataclass, field
from typing import Any, Dict, Optional

from payments.generated import dispute_pb2, events_pb2, frm_pb2, payment_pb2, payouts_pb2, surcharge_pb2


@dataclass
class GrpcConfig:
    """Connection configuration for the gRPC client.

    Field names are snake_case — they are serialised to JSON and sent to the
    Rust FFI layer which deserialises them into GrpcConfigInput.
    
    The connector_config field should contain the connector-specific authentication
    and configuration in the format expected by the server:
    {"config": {"ConnectorName": {"api_key": "...", ...}}}
    """

    endpoint: str
    connector: str
    connector_config: Dict[str, Any]

    def to_json_bytes(self) -> bytes:
        d: dict = {
            "endpoint": self.endpoint,
            "connector": self.connector,
            "connector_config": self.connector_config,
        }
        return json.dumps(d).encode()


class _GrpcFfi:
    """Thin ctypes wrapper around libhyperswitch_grpc_ffi."""

    def __init__(self, lib_path: Optional[str] = None) -> None:
        if lib_path is None:
            here = os.path.dirname(os.path.abspath(__file__))
            ext  = "dylib" if platform.system() == "Darwin" else "so"
            lib_path = os.path.join(here, "generated", f"libhyperswitch_grpc_ffi.{ext}")

        lib = ctypes.CDLL(lib_path)

        self._call = lib.hyperswitch_grpc_call
        self._call.restype  = ctypes.POINTER(ctypes.c_uint8)
        self._call.argtypes = [
            ctypes.c_char_p,
            ctypes.POINTER(ctypes.c_uint8),
            ctypes.c_uint32,
            ctypes.POINTER(ctypes.c_uint8),
            ctypes.c_uint32,
            ctypes.POINTER(ctypes.c_uint32),
        ]

        self._free = lib.hyperswitch_grpc_free
        self._free.restype  = None
        self._free.argtypes = [ctypes.POINTER(ctypes.c_uint8), ctypes.c_uint32]

    def call(self, method: str, config_bytes: bytes, req_bytes: bytes) -> bytes:
        config_arr = (ctypes.c_uint8 * len(config_bytes)).from_buffer_copy(config_bytes)
        req_arr    = (ctypes.c_uint8 * len(req_bytes)).from_buffer_copy(req_bytes)
        out_len    = ctypes.c_uint32(0)

        ptr = self._call(
            method.encode(),
            config_arr, len(config_bytes),
            req_arr,    len(req_bytes),
            ctypes.byref(out_len),
        )
        length = out_len.value
        raw = bytes(ptr[:length])
        self._free(ptr, length)
        return raw


def _call_grpc(ffi: _GrpcFfi, config: GrpcConfig, method: str, req, res_cls):
    """Serialize req, call FFI, parse response or raise on error."""
    config_bytes = config.to_json_bytes()
    req_bytes    = req.SerializeToString()
    raw          = ffi.call(method, config_bytes, req_bytes)

    if not raw:
        raise RuntimeError(f"gRPC error ({method}): empty response from FFI")

    if raw[0] == 1:
        raise RuntimeError(f"gRPC error ({method}): {raw[1:].decode('utf-8', errors='replace')}")

    res = res_cls()
    res.ParseFromString(raw[1:])
    return res


# ── Sub-clients (one per proto service) ──────────────────────────────────────

class GrpcCustomerClient:
    """CustomerService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def customer_create(self, req: payment_pb2.CustomerServiceCreateRequest) -> payment_pb2.CustomerServiceCreateResponse:
        """CustomerService.Create — Create customer record in the payment processor system. Stores customer details for future payment operations without re-sending personal information."""
        return _call_grpc(
            self._ffi, self._config,
            "customer/customer_create",
            req, payment_pb2.CustomerServiceCreateResponse,
        )
    def customer_get(self, req: payment_pb2.CustomerServiceGetRequest) -> payment_pb2.CustomerServiceGetResponse:
        """CustomerService.Get — Retrieves customer details from the payment processor. Callers typically use this before Create to implement get-or-create semantics for connectors that reject duplicates (e.g. Glomopay)."""
        return _call_grpc(
            self._ffi, self._config,
            "customer/customer_get",
            req, payment_pb2.CustomerServiceGetResponse,
        )

class GrpcDisputeClient:
    """DisputeService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def submit_evidence(self, req: dispute_pb2.DisputeServiceSubmitEvidenceRequest) -> dispute_pb2.DisputeServiceSubmitEvidenceResponse:
        """DisputeService.SubmitEvidence — Upload evidence to dispute customer chargeback. Provides documentation like receipts and delivery proof to contest fraudulent transaction claims."""
        return _call_grpc(
            self._ffi, self._config,
            "dispute/submit_evidence",
            req, dispute_pb2.DisputeServiceSubmitEvidenceResponse,
        )
    def dispute_get(self, req: dispute_pb2.DisputeServiceGetRequest) -> payment_pb2.DisputeResponse:
        """DisputeService.Get — Retrieve dispute status and evidence submission state. Tracks dispute progress through bank review process for informed decision-making."""
        return _call_grpc(
            self._ffi, self._config,
            "dispute/dispute_get",
            req, payment_pb2.DisputeResponse,
        )
    def defend(self, req: dispute_pb2.DisputeServiceDefendRequest) -> dispute_pb2.DisputeServiceDefendResponse:
        """DisputeService.Defend — Submit defense with reason code for dispute. Presents formal argument against customer's chargeback claim with supporting documentation."""
        return _call_grpc(
            self._ffi, self._config,
            "dispute/defend",
            req, dispute_pb2.DisputeServiceDefendResponse,
        )
    def accept(self, req: dispute_pb2.DisputeServiceAcceptRequest) -> dispute_pb2.DisputeServiceAcceptResponse:
        """DisputeService.Accept — Concede dispute and accepts chargeback loss. Acknowledges liability and stops dispute defense process when evidence is insufficient."""
        return _call_grpc(
            self._ffi, self._config,
            "dispute/accept",
            req, dispute_pb2.DisputeServiceAcceptResponse,
        )

class GrpcEventClient:
    """EventService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def parse_event(self, req: events_pb2.EventServiceParseRequest) -> events_pb2.EventServiceParseResponse:
        """EventService.ParseEvent — Parse a raw webhook payload without credentials. Returns resource reference and event type — sufficient to resolve secrets or early-exit."""
        return _call_grpc(
            self._ffi, self._config,
            "event/parse_event",
            req, events_pb2.EventServiceParseResponse,
        )
    def handle_event(self, req: events_pb2.EventServiceHandleRequest) -> events_pb2.EventServiceHandleResponse:
        """EventService.HandleEvent — Verify webhook source and return a unified typed response. Response mirrors PaymentService.Get / RefundService.Get / DisputeService.Get."""
        return _call_grpc(
            self._ffi, self._config,
            "event/handle_event",
            req, events_pb2.EventServiceHandleResponse,
        )
    def notify_connector(self, req: payment_pb2.NotifyConnectorRequest) -> payment_pb2.NotifyConnectorResponse:
        """EventService.NotifyConnector — Notify connectors about events (payment succeeded, refund succeeded, refund failed)."""
        return _call_grpc(
            self._ffi, self._config,
            "event/notify_connector",
            req, payment_pb2.NotifyConnectorResponse,
        )

class GrpcFraudAndRiskManagementClient:
    """FraudAndRiskManagementService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def pre_risk_check(self, req: frm_pb2.FrmServicePreRiskCheckRequest) -> frm_pb2.FrmServicePreRiskCheckResponse:
        """FraudAndRiskManagementService.PreRiskCheck — Evaluate fraud risk before payment processing. Analyzes transaction details, customer behavior, and device fingerprints to determine if the payment should proceed, be rejected, or flagged for manual review."""
        return _call_grpc(
            self._ffi, self._config,
            "fraud_and_risk_management/pre_risk_check",
            req, frm_pb2.FrmServicePreRiskCheckResponse,
        )
    def post_risk_check(self, req: frm_pb2.FrmServicePostRiskCheckRequest) -> frm_pb2.FrmServicePostRiskCheckResponse:
        """FraudAndRiskManagementService.PostRiskCheck — Evaluate fraud risk after payment processing. Analyzes payment outcomes and post-transaction signals to refine risk models and detect chargeback fraud."""
        return _call_grpc(
            self._ffi, self._config,
            "fraud_and_risk_management/post_risk_check",
            req, frm_pb2.FrmServicePostRiskCheckResponse,
        )

class GrpcMerchantAuthenticationClient:
    """MerchantAuthenticationService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def create_server_authentication_token(self, req: payment_pb2.MerchantAuthenticationServiceCreateServerAuthenticationTokenRequest) -> payment_pb2.MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse:
        """MerchantAuthenticationService.CreateServerAuthenticationToken — Generate short-lived connector authentication token. Provides secure credentials for connector API access without storing secrets client-side."""
        return _call_grpc(
            self._ffi, self._config,
            "merchant_authentication/create_server_authentication_token",
            req, payment_pb2.MerchantAuthenticationServiceCreateServerAuthenticationTokenResponse,
        )
    def create_server_session_authentication_token(self, req: payment_pb2.MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenRequest) -> payment_pb2.MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse:
        """MerchantAuthenticationService.CreateServerSessionAuthenticationToken — Create a server-side session with the connector. Establishes session state for multi-step operations like 3DS verification or wallet authorization."""
        return _call_grpc(
            self._ffi, self._config,
            "merchant_authentication/create_server_session_authentication_token",
            req, payment_pb2.MerchantAuthenticationServiceCreateServerSessionAuthenticationTokenResponse,
        )
    def create_client_authentication_token(self, req: payment_pb2.MerchantAuthenticationServiceCreateClientAuthenticationTokenRequest) -> payment_pb2.MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse:
        """MerchantAuthenticationService.CreateClientAuthenticationToken — Initialize client-facing SDK sessions for wallets, device fingerprinting, etc. Returns structured data the client SDK needs to render payment/verification UI."""
        return _call_grpc(
            self._ffi, self._config,
            "merchant_authentication/create_client_authentication_token",
            req, payment_pb2.MerchantAuthenticationServiceCreateClientAuthenticationTokenResponse,
        )

class GrpcPaymentMethodAuthenticationClient:
    """PaymentMethodAuthenticationService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def pre_authenticate(self, req: payment_pb2.PaymentMethodAuthenticationServicePreAuthenticateRequest) -> payment_pb2.PaymentMethodAuthenticationServicePreAuthenticateResponse:
        """PaymentMethodAuthenticationService.PreAuthenticate — Initiate 3DS flow before payment authorization. Collects device data and prepares authentication context for frictionless or challenge-based verification."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method_authentication/pre_authenticate",
            req, payment_pb2.PaymentMethodAuthenticationServicePreAuthenticateResponse,
        )
    def authenticate(self, req: payment_pb2.PaymentMethodAuthenticationServiceAuthenticateRequest) -> payment_pb2.PaymentMethodAuthenticationServiceAuthenticateResponse:
        """PaymentMethodAuthenticationService.Authenticate — Execute 3DS challenge or frictionless verification. Authenticates customer via bank challenge or behind-the-scenes verification for fraud prevention."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method_authentication/authenticate",
            req, payment_pb2.PaymentMethodAuthenticationServiceAuthenticateResponse,
        )
    def post_authenticate(self, req: payment_pb2.PaymentMethodAuthenticationServicePostAuthenticateRequest) -> payment_pb2.PaymentMethodAuthenticationServicePostAuthenticateResponse:
        """PaymentMethodAuthenticationService.PostAuthenticate — Validate authentication results with the issuing bank. Processes bank's authentication decision to determine if payment can proceed."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method_authentication/post_authenticate",
            req, payment_pb2.PaymentMethodAuthenticationServicePostAuthenticateResponse,
        )

class GrpcPaymentMethodClient:
    """PaymentMethodService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def tokenize(self, req: payment_pb2.PaymentMethodServiceTokenizeRequest) -> payment_pb2.PaymentMethodServiceTokenizeResponse:
        """PaymentMethodService.Tokenize — Tokenize payment method for secure storage. Replaces raw card details with secure token for one-click payments and recurring billing."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/tokenize",
            req, payment_pb2.PaymentMethodServiceTokenizeResponse,
        )
    def create(self, req: payment_pb2.PaymentMethodServiceCreateRequest) -> payment_pb2.PaymentMethodServiceCreateResponse:
        """PaymentMethodService.Create — Create payment method at connector. Establishes a new payment method and returns connector-specific details."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/create",
            req, payment_pb2.PaymentMethodServiceCreateResponse,
        )
    def payment_method_get(self, req: payment_pb2.PaymentMethodServiceGetRequest) -> payment_pb2.PaymentMethodServiceGetResponse:
        """PaymentMethodService.Get — Retrieve payment instrument details and credentials from the payment processor."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/payment_method_get",
            req, payment_pb2.PaymentMethodServiceGetResponse,
        )
    def get_account_details(self, req: payment_pb2.PaymentMethodServiceGetAccountDetailsRequest) -> payment_pb2.PaymentMethodServiceGetAccountDetailsResponse:
        """PaymentMethodService.GetAccountDetails — Retrieve provider-reported details of the account associated with a payment method, such as registered names and contact details. Does not verify ownership."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/get_account_details",
            req, payment_pb2.PaymentMethodServiceGetAccountDetailsResponse,
        )
    def refresh(self, req: payment_pb2.PaymentMethodServiceRefreshRequest) -> payment_pb2.PaymentMethodServiceRefreshResponse:
        """PaymentMethodService.Refresh — Refresh a payment method the caller already holds in full. The request carries the instrument itself, not a reference to it: use Refresh when you own the complete payment method details and the provider exposes an endpoint that evaluates them."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/refresh",
            req, payment_pb2.PaymentMethodServiceRefreshResponse,
        )
    def recharge(self, req: payment_pb2.PaymentMethodServiceRechargeRequest) -> payment_pb2.PaymentMethodServiceRechargeResponse:
        """PaymentMethodService.Recharge — Recharge a payment method (wallet, gift card, prepaid card) with funds."""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/recharge",
            req, payment_pb2.PaymentMethodServiceRechargeResponse,
        )
    def eligibility(self, req: payment_pb2.PaymentMethodServiceEligibilityRequest) -> payment_pb2.PaymentMethodServiceEligibilityResponse:
        """PaymentMethodService.Eligibility — Check if the payment method is eligible for the transaction (e.g. BNPL pre-checkout check)"""
        return _call_grpc(
            self._ffi, self._config,
            "payment_method/eligibility",
            req, payment_pb2.PaymentMethodServiceEligibilityResponse,
        )

class GrpcPaymentClient:
    """PaymentService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def authorize(self, req: payment_pb2.PaymentServiceAuthorizeRequest) -> payment_pb2.PaymentServiceAuthorizeResponse:
        """PaymentService.Authorize — Authorize a payment amount on a payment method. This reserves funds without capturing them, essential for verifying availability before finalizing."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/authorize",
            req, payment_pb2.PaymentServiceAuthorizeResponse,
        )
    def get(self, req: payment_pb2.PaymentServiceGetRequest) -> payment_pb2.PaymentServiceGetResponse:
        """PaymentService.Get — Retrieve current payment status from the payment processor. Enables synchronization between your system and payment processors for accurate state tracking."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/get",
            req, payment_pb2.PaymentServiceGetResponse,
        )
    def void(self, req: payment_pb2.PaymentServiceVoidRequest) -> payment_pb2.PaymentServiceVoidResponse:
        """PaymentService.Void — Cancel an authorized payment that has not been captured. Releases held funds back to the customer's payment method when a transaction cannot be completed."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/void",
            req, payment_pb2.PaymentServiceVoidResponse,
        )
    def reverse(self, req: payment_pb2.PaymentServiceReverseRequest) -> payment_pb2.PaymentServiceReverseResponse:
        """PaymentService.Reverse — Reverse a captured payment in full. Initiates a complete refund when you need to cancel a settled transaction rather than just an authorization."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/reverse",
            req, payment_pb2.PaymentServiceReverseResponse,
        )
    def capture(self, req: payment_pb2.PaymentServiceCaptureRequest) -> payment_pb2.PaymentServiceCaptureResponse:
        """PaymentService.Capture — Finalize an authorized payment by transferring funds. Captures the authorized amount to complete the transaction and move funds to your merchant account."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/capture",
            req, payment_pb2.PaymentServiceCaptureResponse,
        )
    def create_order(self, req: payment_pb2.PaymentServiceCreateOrderRequest) -> payment_pb2.PaymentServiceCreateOrderResponse:
        """PaymentService.CreateOrder — Create a payment order for later processing. Establishes a transaction context that can be authorized or captured in subsequent API calls."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/create_order",
            req, payment_pb2.PaymentServiceCreateOrderResponse,
        )
    def refund(self, req: payment_pb2.PaymentServiceRefundRequest) -> payment_pb2.RefundResponse:
        """PaymentService.Refund — Process a partial or full refund for a captured payment. Returns funds to the customer when goods are returned or services are cancelled."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/refund",
            req, payment_pb2.RefundResponse,
        )
    def incremental_authorization(self, req: payment_pb2.PaymentServiceIncrementalAuthorizationRequest) -> payment_pb2.PaymentServiceIncrementalAuthorizationResponse:
        """PaymentService.IncrementalAuthorization — Increase the authorized amount for an existing payment. Enables you to capture additional funds when the transaction amount changes after initial authorization."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/incremental_authorization",
            req, payment_pb2.PaymentServiceIncrementalAuthorizationResponse,
        )
    def verify_redirect_response(self, req: payment_pb2.PaymentServiceVerifyRedirectResponseRequest) -> payment_pb2.PaymentServiceVerifyRedirectResponseResponse:
        """PaymentService.VerifyRedirectResponse — Verify and process redirect responses from 3D Secure or other external flows. Validates authentication results and updates payment state accordingly."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/verify_redirect_response",
            req, payment_pb2.PaymentServiceVerifyRedirectResponseResponse,
        )
    def setup_recurring(self, req: payment_pb2.PaymentServiceSetupRecurringRequest) -> payment_pb2.PaymentServiceSetupRecurringResponse:
        """PaymentService.SetupRecurring — Configure a payment method for recurring billing. Sets up the mandate and payment details needed for future automated charges."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/setup_recurring",
            req, payment_pb2.PaymentServiceSetupRecurringResponse,
        )
    def token_authorize(self, req: payment_pb2.PaymentServiceTokenAuthorizeRequest) -> payment_pb2.PaymentServiceAuthorizeResponse:
        """PaymentService.TokenAuthorize — Authorize using a connector-issued payment method token."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/token_authorize",
            req, payment_pb2.PaymentServiceAuthorizeResponse,
        )
    def token_setup_recurring(self, req: payment_pb2.PaymentServiceTokenSetupRecurringRequest) -> payment_pb2.PaymentServiceSetupRecurringResponse:
        """PaymentService.TokenSetupRecurring — Setup a recurring mandate using a connector token."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/token_setup_recurring",
            req, payment_pb2.PaymentServiceSetupRecurringResponse,
        )
    def proxy_authorize(self, req: payment_pb2.PaymentServiceProxyAuthorizeRequest) -> payment_pb2.PaymentServiceAuthorizeResponse:
        """PaymentService.ProxyAuthorize — Authorize using vault-aliased card data. Proxy substitutes before connector."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/proxy_authorize",
            req, payment_pb2.PaymentServiceAuthorizeResponse,
        )
    def proxy_setup_recurring(self, req: payment_pb2.PaymentServiceProxySetupRecurringRequest) -> payment_pb2.PaymentServiceSetupRecurringResponse:
        """PaymentService.ProxySetupRecurring — Setup recurring mandate using vault-aliased card data."""
        return _call_grpc(
            self._ffi, self._config,
            "payment/proxy_setup_recurring",
            req, payment_pb2.PaymentServiceSetupRecurringResponse,
        )

class GrpcPayoutClient:
    """PayoutService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def payout_create(self, req: payouts_pb2.PayoutServiceCreateRequest) -> payouts_pb2.PayoutServiceCreateResponse:
        """PayoutService.Create — Creates a payout."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/payout_create",
            req, payouts_pb2.PayoutServiceCreateResponse,
        )
    def transfer(self, req: payouts_pb2.PayoutServiceTransferRequest) -> payouts_pb2.PayoutServiceTransferResponse:
        """PayoutService.Transfer — Creates a payout fund transfer."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/transfer",
            req, payouts_pb2.PayoutServiceTransferResponse,
        )
    def payout_get(self, req: payouts_pb2.PayoutServiceGetRequest) -> payouts_pb2.PayoutServiceGetResponse:
        """PayoutService.Get — Retrieve payout details."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/payout_get",
            req, payouts_pb2.PayoutServiceGetResponse,
        )
    def payout_void(self, req: payouts_pb2.PayoutServiceVoidRequest) -> payouts_pb2.PayoutServiceVoidResponse:
        """PayoutService.Void — Void a payout."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/payout_void",
            req, payouts_pb2.PayoutServiceVoidResponse,
        )
    def stage(self, req: payouts_pb2.PayoutServiceStageRequest) -> payouts_pb2.PayoutServiceStageResponse:
        """PayoutService.Stage — Stage the payout."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/stage",
            req, payouts_pb2.PayoutServiceStageResponse,
        )
    def create_link(self, req: payouts_pb2.PayoutServiceCreateLinkRequest) -> payouts_pb2.PayoutServiceCreateLinkResponse:
        """PayoutService.CreateLink — Creates a link between the recipient and the payout."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/create_link",
            req, payouts_pb2.PayoutServiceCreateLinkResponse,
        )
    def create_recipient(self, req: payouts_pb2.PayoutServiceCreateRecipientRequest) -> payouts_pb2.PayoutServiceCreateRecipientResponse:
        """PayoutService.CreateRecipient — Create payout recipient."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/create_recipient",
            req, payouts_pb2.PayoutServiceCreateRecipientResponse,
        )
    def enroll_disburse_account(self, req: payouts_pb2.PayoutServiceEnrollDisburseAccountRequest) -> payouts_pb2.PayoutServiceEnrollDisburseAccountResponse:
        """PayoutService.EnrollDisburseAccount — Enroll disburse account."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/enroll_disburse_account",
            req, payouts_pb2.PayoutServiceEnrollDisburseAccountResponse,
        )
    def payout_eligibility(self, req: payouts_pb2.PayoutMethodEligibilityRequest) -> payouts_pb2.PayoutMethodEligibilityResponse:
        """PayoutService.Eligibility — Check eligibility of a payout before initiating it (e.g. SEPA VoP / payee verification)."""
        return _call_grpc(
            self._ffi, self._config,
            "payout/payout_eligibility",
            req, payouts_pb2.PayoutMethodEligibilityResponse,
        )

class GrpcRecurringPaymentClient:
    """RecurringPaymentService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def charge(self, req: payment_pb2.RecurringPaymentServiceChargeRequest) -> payment_pb2.RecurringPaymentServiceChargeResponse:
        """RecurringPaymentService.Charge — Charge using an existing stored recurring payment instruction. Processes repeat payments for subscriptions or recurring billing without collecting payment details."""
        return _call_grpc(
            self._ffi, self._config,
            "recurring_payment/charge",
            req, payment_pb2.RecurringPaymentServiceChargeResponse,
        )
    def revoke(self, req: payment_pb2.RecurringPaymentServiceRevokeRequest) -> payment_pb2.RecurringPaymentServiceRevokeResponse:
        """RecurringPaymentService.Revoke — Cancel an existing recurring payment mandate. Stops future automatic charges on customer's stored consent for subscription cancellations."""
        return _call_grpc(
            self._ffi, self._config,
            "recurring_payment/revoke",
            req, payment_pb2.RecurringPaymentServiceRevokeResponse,
        )
    def recurring_get(self, req: payment_pb2.RecurringPaymentServiceGetRequest) -> payment_pb2.RecurringPaymentServiceGetResponse:
        """RecurringPaymentService.Get — RecurringPaymentService.Get"""
        return _call_grpc(
            self._ffi, self._config,
            "recurring_payment/recurring_get",
            req, payment_pb2.RecurringPaymentServiceGetResponse,
        )

class GrpcRefundClient:
    """RefundService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def refund_get(self, req: payment_pb2.RefundServiceGetRequest) -> payment_pb2.RefundResponse:
        """RefundService.Get — Retrieve refund status from the payment processor. Tracks refund progress through processor settlement for accurate customer communication."""
        return _call_grpc(
            self._ffi, self._config,
            "refund/refund_get",
            req, payment_pb2.RefundResponse,
        )
    def void_post_refund(self, req: payment_pb2.RefundServiceVoidPostRefundRequest) -> payment_pb2.RefundResponse:
        """RefundService.VoidPostRefund — Void/reverse a refund before processor settlement."""
        return _call_grpc(
            self._ffi, self._config,
            "refund/void_post_refund",
            req, payment_pb2.RefundResponse,
        )

class GrpcSurchargeClient:
    """SurchargeService — gRPC sub-client."""

    def __init__(self, ffi: _GrpcFfi, config: GrpcConfig) -> None:
        self._ffi    = ffi
        self._config = config

    def calculate(self, req: surcharge_pb2.SurchargeServiceCalculateRequest) -> surcharge_pb2.SurchargeServiceCalculateResponse:
        """SurchargeService.Calculate — Calculate surcharge fees for a payment amount before processing."""
        return _call_grpc(
            self._ffi, self._config,
            "surcharge/calculate",
            req, surcharge_pb2.SurchargeServiceCalculateResponse,
        )
    def surcharge_refund_init(self, req: surcharge_pb2.SurchargeServiceSurchargeRefundInitRequest) -> surcharge_pb2.SurchargeServiceSurchargeRefundInitResponse:
        """SurchargeService.SurchargeRefundInit — Initiate a full or partial surcharge refund."""
        return _call_grpc(
            self._ffi, self._config,
            "surcharge/surcharge_refund_init",
            req, surcharge_pb2.SurchargeServiceSurchargeRefundInitResponse,
        )
    def surcharge_refund_complete(self, req: surcharge_pb2.SurchargeServiceSurchargeRefundCompleteRequest) -> surcharge_pb2.SurchargeServiceSurchargeRefundCompleteResponse:
        """SurchargeService.SurchargeRefundComplete — Complete a previously initiated surcharge refund."""
        return _call_grpc(
            self._ffi, self._config,
            "surcharge/surcharge_refund_complete",
            req, surcharge_pb2.SurchargeServiceSurchargeRefundCompleteResponse,
        )

# ── Top-level GrpcClient ──────────────────────────────────────────────────────


class GrpcClient:
    """Top-level gRPC client for the connector-service.

    Each sub-client corresponds to one proto service.  Auth headers from
    ``GrpcConfig`` are injected automatically on every call via the Rust FFI layer.

    Example::

        client = GrpcClient(GrpcConfig(
            endpoint  = "http://localhost:8000",
            connector = "stripe",
            connector_config = {"config": {"Stripe": {"api_key": "sk_test_..."}}},
        ))
        res = client.customer.customer_create(...)
        res = client.dispute.submit_evidence(...)
        res = client.event.parse_event(...)
        res = client.fraud_and_risk_management.pre_risk_check(...)
    """

    customer: GrpcCustomerClient
    dispute: GrpcDisputeClient
    event: GrpcEventClient
    fraud_and_risk_management: GrpcFraudAndRiskManagementClient
    merchant_authentication: GrpcMerchantAuthenticationClient
    payment_method_authentication: GrpcPaymentMethodAuthenticationClient
    payment_method: GrpcPaymentMethodClient
    payment: GrpcPaymentClient
    payout: GrpcPayoutClient
    recurring_payment: GrpcRecurringPaymentClient
    refund: GrpcRefundClient
    surcharge: GrpcSurchargeClient

    def __init__(self, config: GrpcConfig, lib_path: Optional[str] = None) -> None:
        ffi = _GrpcFfi(lib_path)
        self.customer = GrpcCustomerClient(ffi, config)
        self.dispute = GrpcDisputeClient(ffi, config)
        self.event = GrpcEventClient(ffi, config)
        self.fraud_and_risk_management = GrpcFraudAndRiskManagementClient(ffi, config)
        self.merchant_authentication = GrpcMerchantAuthenticationClient(ffi, config)
        self.payment_method_authentication = GrpcPaymentMethodAuthenticationClient(ffi, config)
        self.payment_method = GrpcPaymentMethodClient(ffi, config)
        self.payment = GrpcPaymentClient(ffi, config)
        self.payout = GrpcPayoutClient(ffi, config)
        self.recurring_payment = GrpcRecurringPaymentClient(ffi, config)
        self.refund = GrpcRefundClient(ffi, config)
        self.surcharge = GrpcSurchargeClient(ffi, config)
