# This file is auto-generated. Do not edit manually.
# Replace YOUR_API_KEY and placeholder values with real data.
# Regenerate: python3 scripts/generate-connector-docs.py ecpay
#
# Ecpay — all integration scenarios and flows in one file.
# Run a scenario:  python3 ecpay.py checkout_card

import asyncio
import sys
from payments import PaymentClient
from payments import EventClient
from payments import RefundClient
from payments.generated import common_types_pb2, events_pb2, payment_methods_pb2, payment_pb2, sdk_config_pb2

SUPPORTED_FLOWS = ["capture", "get", "parse_event", "refund", "refund_get", "void"]

_default_config = sdk_config_pb2.ConnectorConfig(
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




def _build_capture_request(connector_transaction_id: str):
    return payment_pb2.PaymentServiceCaptureRequest(
        merchant_capture_id="probe_capture_001",  # Identification.
        connector_transaction_id=connector_transaction_id,
        amount_to_capture=common_types_pb2.Money(  # Capture Details.
            minor_amount=10000,
            currency=common_types_pb2.Currency.Value("TWD"),
        ),
        connector_feature_data=payment_methods_pb2.SecretString(value="{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"),  # Connector-specific metadata for the transaction.
    )

def _build_get_request(connector_transaction_id: str):
    return payment_pb2.PaymentServiceGetRequest(
        merchant_transaction_id="probe_merchant_txn_001",  # Identification.
        connector_transaction_id=connector_transaction_id,
        amount=common_types_pb2.Money(  # Amount Information.
            minor_amount=1000,
            currency=common_types_pb2.Currency.Value("USD"),
        ),
    )

def _build_parse_event_request():
    return events_pb2.EventServiceParseRequest(
        request_details=payment_pb2.RequestDetails(
            method=payment_pb2.HttpMethod.Value("HTTP_METHOD_POST"),  # HTTP method of the request (e.g., GET, POST).
            uri="https://example.com/webhook",  # URI of the request.
            headers={},  # Headers of the HTTP request.
            body="AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=".encode(),  # Body of the HTTP request.
        ),
    )

def _build_refund_request(connector_transaction_id: str):
    return payment_pb2.PaymentServiceRefundRequest(
        merchant_refund_id="probe_refund_001",  # Identification.
        connector_transaction_id=connector_transaction_id,
        payment_amount=1000,  # Amount Information.
        refund_amount=common_types_pb2.Money(
            minor_amount=1000,
            currency=common_types_pb2.Currency.Value("TWD"),
        ),
        reason="customer_request",  # Reason for the refund.
        connector_feature_data=payment_methods_pb2.SecretString(value="{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"),  # Connector-specific metadata for the transaction.
    )

def _build_refund_get_request():
    return payment_pb2.RefundServiceGetRequest(
        merchant_refund_id="probe_refund_001",  # Identification.
        connector_transaction_id="fdc6b67491bf140ce457",
        refund_id="probe_refund_id_001",  # Deprecated.
        connector_refund_id="14815341-probe_refund_id_001",
        refund_amount=common_types_pb2.Money(  # Amount Information.
            minor_amount=1000,
            currency=common_types_pb2.Currency.Value("TWD"),
        ),
    )

def _build_void_request(connector_transaction_id: str):
    return payment_pb2.PaymentServiceVoidRequest(
        merchant_void_id="probe_void_001",  # Identification.
        connector_transaction_id=connector_transaction_id,
        connector_feature_data=payment_methods_pb2.SecretString(value="{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"),  # Connector-specific metadata for the transaction.
    )
async def process_capture(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: PaymentService.Capture"""
    payment_client = PaymentClient(config)

    capture_response = await payment_client.capture(_build_capture_request("fdc6b67491bf140ce457"))

    return {"status": capture_response.status}


async def process_get(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: PaymentService.Get"""
    payment_client = PaymentClient(config)

    get_response = await payment_client.get(_build_get_request("fdc6b67491bf140ce457"))

    return {"status": get_response.status}


async def process_parse_event(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: EventService.ParseEvent"""
    event_client = EventClient(config)

    parse_response = event_client.parse_event(_build_parse_event_request())

    return {"event_type": parse_response.event_type}


async def process_refund(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: PaymentService.Refund"""
    payment_client = PaymentClient(config)

    refund_response = await payment_client.refund(_build_refund_request("fdc6b67491bf140ce457"))

    return {"status": refund_response.status}


async def process_refund_get(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: RefundService.Get"""
    refund_client = RefundClient(config)

    refund_response = await refund_client.refund_get(_build_refund_get_request())

    return {"status": refund_response.status}


async def process_void(merchant_transaction_id: str, config: sdk_config_pb2.ConnectorConfig = _default_config):
    """Flow: PaymentService.Void"""
    payment_client = PaymentClient(config)

    void_response = await payment_client.void(_build_void_request("fdc6b67491bf140ce457"))

    return {"status": void_response.status}

if __name__ == "__main__":
    scenario = sys.argv[1] if len(sys.argv) > 1 else "capture"
    fn = globals().get(f"process_{scenario}")
    if not fn:
        available = [k[8:] for k in globals() if k.startswith("process_")]
        print(f"Unknown scenario: {scenario}. Available: {available}", file=sys.stderr)
        sys.exit(1)
    asyncio.run(fn("order_001"))
