"""Static name tables joining source, probe and proto: flow marker -> station, aliases, metro phases and station order,
pre-step hooks, wire formats. Station ids are proto "Service.Rpc" strings; model.py checks each one against the protos
at build time, so a renamed RPC fails the build instead of silently dropping a station."""

MARKER_TO_STATION = {
    "Authorize": "PaymentService.Authorize",
    "PSync": "PaymentService.Get",
    "Capture": "PaymentService.Capture",
    "Void": "PaymentService.Void",
    "VoidPC": "PaymentService.Reverse",
    "Refund": "PaymentService.Refund",
    "RSync": "RefundService.Get",
    "VoidPostRefund": "RefundService.VoidPostRefund",
    "SetupMandate": "PaymentService.SetupRecurring",
    "RepeatPayment": "RecurringPaymentService.Charge",
    "MandateRevoke": "RecurringPaymentService.Revoke",
    "IncrementalAuthorization": "PaymentService.IncrementalAuthorization",
    "CreateOrder": "PaymentService.CreateOrder",
    "ServerAuthenticationToken": "MerchantAuthenticationService.CreateServerAuthenticationToken",
    "ServerSessionAuthenticationToken": "MerchantAuthenticationService.CreateServerSessionAuthenticationToken",
    "ClientAuthenticationToken": "MerchantAuthenticationService.CreateClientAuthenticationToken",
    "CreateConnectorCustomer": "CustomerService.Create",
    "GetConnectorCustomer": "CustomerService.Get",
    "PaymentMethodToken": "PaymentMethodService.Tokenize",
    "PreAuthenticate": "PaymentMethodAuthenticationService.PreAuthenticate",
    "Authenticate": "PaymentMethodAuthenticationService.Authenticate",
    "PostAuthenticate": "PaymentMethodAuthenticationService.PostAuthenticate",
    "Accept": "DisputeService.Accept",
    "DefendDispute": "DisputeService.Defend",
    "SubmitEvidence": "DisputeService.SubmitEvidence",
    # The flow_marker of each implement_connector_operation! in grpc-server/src/server/payments.rs (PaymentMethodService)
    "CreatePaymentMethod": "PaymentMethodService.Create",
    "GetPaymentMethod": "PaymentMethodService.Get",
    "GetPaymentMethodAccountDetails": "PaymentMethodService.GetAccountDetails",
    "Recharge": "PaymentMethodService.Recharge",
    "RefreshPaymentMethod": "PaymentMethodService.Refresh",
    "PaymentMethodEligibility": "PaymentMethodService.Eligibility",
    # VerifyWebhookSource stays unmapped: it is a step inside EventService.HandleEvent (events.rs), not an RPC.
}

# Stations with no flow marker -> the station whose implementation they need (None: probe / webhook evidence only).
MARKERLESS = {
    "PaymentService.TokenAuthorize": "PaymentService.Authorize",
    "PaymentService.ProxyAuthorize": "PaymentService.Authorize",
    "PaymentService.TokenSetupRecurring": "PaymentService.SetupRecurring",
    "PaymentService.ProxySetupRecurring": "PaymentService.SetupRecurring",
    "PaymentService.VerifyRedirectResponse": None,
    "EventService.ParseEvent": None,
    "EventService.HandleEvent": None,
}

# Other names a station goes by (flow marker, hyperswitch flow, log label). main has no CompleteAuthorize RPC.
ALIASES = {
    "PaymentService.Reverse": ["VoidPC", "PostCaptureVoid", "VoidPostCapture", "VoidPc"],
    "PaymentService.SetupRecurring": ["SetupMandate"],
    "RecurringPaymentService.Charge": ["RepeatPayment", "MIT"],
    "MerchantAuthenticationService.CreateServerAuthenticationToken": ["AccessToken", "CreateAccessToken"],
    "MerchantAuthenticationService.CreateClientAuthenticationToken": ["SessionToken (SDK)", "ClientAuthToken"],
    "PaymentService.Authorize": ["CompleteAuthorize (second pass)"],
    "PaymentService.Get": ["PSync"],
    "RefundService.Get": ["RSync"],
}

PHASES = [
    {"id": "sign_in", "label": "Sign-in"},
    {"id": "client", "label": "Client"},
    {"id": "setup", "label": "Setup"},
    {"id": "authenticate", "label": "Authenticate"},
    {"id": "pay", "label": "Pay"},
    {"id": "adjust", "label": "Adjust"},
    {"id": "follow_up", "label": "Follow-up"},
    {"id": "events", "label": "Events"},
    {"id": "other", "label": "Other"},  # not drawn on the metro; still knowledge-graph nodes
]

# The metro's columns, left to right (spec, Metro section). Every other RPC is phase "other".
STATION_ORDER = [
    ("sign_in", "MerchantAuthenticationService.CreateServerAuthenticationToken"),
    ("sign_in", "MerchantAuthenticationService.CreateServerSessionAuthenticationToken"),
    ("client", "MerchantAuthenticationService.CreateClientAuthenticationToken"),
    ("setup", "CustomerService.Create"),
    ("setup", "PaymentService.CreateOrder"),
    ("setup", "PaymentMethodService.Tokenize"),
    ("authenticate", "PaymentMethodAuthenticationService.PreAuthenticate"),
    ("authenticate", "PaymentMethodAuthenticationService.Authenticate"),
    ("authenticate", "PaymentMethodAuthenticationService.PostAuthenticate"),
    ("pay", "PaymentService.Authorize"),
    ("pay", "PaymentService.TokenAuthorize"),
    ("pay", "PaymentService.ProxyAuthorize"),
    ("pay", "PaymentService.SetupRecurring"),
    ("pay", "RecurringPaymentService.Charge"),
    ("adjust", "PaymentService.IncrementalAuthorization"),
    ("adjust", "PaymentService.Capture"),
    ("adjust", "PaymentService.Void"),
    ("adjust", "PaymentService.Reverse"),
    ("follow_up", "PaymentService.Get"),
    ("follow_up", "PaymentService.VerifyRedirectResponse"),
    ("follow_up", "PaymentService.Refund"),
    ("follow_up", "RefundService.Get"),
    ("follow_up", "RefundService.VoidPostRefund"),
    ("follow_up", "RecurringPaymentService.Revoke"),
    ("events", "EventService.ParseEvent"),
    ("events", "EventService.HandleEvent"),
]

# ValidationTrait should_* hooks (crates/types-traits/interfaces/src/connector_types.rs) -> the pre-step station.
PRE_STEP_HOOKS = {
    "should_do_access_token": "MerchantAuthenticationService.CreateServerAuthenticationToken",
    "should_do_session_token": "MerchantAuthenticationService.CreateServerSessionAuthenticationToken",
    "should_do_order_create": "PaymentService.CreateOrder",
    "should_create_connector_customer": "CustomerService.Create",
    "should_do_payment_method_token": "PaymentMethodService.Tokenize",
}
# ValidationTrait hooks that are not payment pre-steps. Any other should_* hook found in source fails the build.
SKIPPED_HOOKS = {
    "should_get_connector_customer": "get-or-create lookup inside the CustomerService.Create pre-step (composite)",
    "should_do_get_account_details": "PaymentMethodService composite flow (plaid), not a payment pre-step",
}

PM_AWARE_FLOWS = {"authorize", "tokenize"}  # probe flow keys probed once per payment method

# curl_request kind -> wire format. Only BODY_KINDS are compared with the probe's content-type (Dynamic is not).
MACRO_FORMAT = {"Json": "json", "FormUrlEncoded": "form", "SoapXml": "xml", "Xml": "xml", "FormData": "multipart",
                "Dynamic": "other"}
BODY_KINDS = {"Json", "FormUrlEncoded", "SoapXml", "Xml", "FormData"}

FAMILIES = [
    {"id": "one_time", "label": "One-time"},
    {"id": "mandate_setup", "label": "Mandate setup"},
    {"id": "recurring", "label": "Recurring"},
    {"id": "capture", "label": "Capture"},
    {"id": "authentication", "label": "Authentication"},
    {"id": "wallet", "label": "Wallet"},
    {"id": "discovered", "label": "Found in code"},
]
SIDE_STEPS = [
    {"id": "wallet_sheet", "label": "Wallet sheet"},
    {"id": "challenge_3ds", "label": "3DS challenge"},
    {"id": "redirect", "label": "Redirect"},
    {"id": "external_3ds", "label": "External 3DS"},
]
