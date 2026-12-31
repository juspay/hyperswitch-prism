// This file is auto-generated. Do not edit manually.
// Replace YOUR_API_KEY and placeholder values with real data.
// Regenerate: python3 scripts/generate-connector-docs.py ecpay
//
// Ecpay — all integration scenarios and flows in one file.
// Run a scenario:  npx tsx ecpay.ts checkout_autocapture

import { PaymentClient, EventClient, RefundClient, types } from 'hyperswitch-prism';
const { Environment, Currency, HttpMethod } = types;
export const SUPPORTED_FLOWS = ["capture", "get", "parse_event", "refund", "refund_get", "void"];

const _defaultConfig: types.IConnectorConfig = {
    options: {
        environment: Environment.SANDBOX,
    },
    connectorConfig: {
        ecpay: {
            merchantId: { value: 'YOUR_MERCHANT_ID' },
            hashKey: { value: 'YOUR_HASH_KEY' },
            hashIv: { value: 'YOUR_HASH_IV' },
            creditCheckCode: { value: 'YOUR_CREDIT_CHECK_CODE' },
            baseUrl: 'YOUR_BASE_URL',
        }
    },
};


function _buildCaptureRequest(connectorTransactionId: string): types.IPaymentServiceCaptureRequest {
    return {
        "merchantCaptureId": "probe_capture_001",  // Identification.
        "connectorTransactionId": connectorTransactionId,
        "amountToCapture": {  // Capture Details.
            "minorAmount": 10000,
            "currency": Currency.TWD
        },
        "connectorFeatureData": {"value": "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"}  // Connector-specific metadata for the transaction.
    };
}

function _buildGetRequest(connectorTransactionId: string): types.IPaymentServiceGetRequest {
    return {
        "merchantTransactionId": "probe_merchant_txn_001",  // Identification.
        "connectorTransactionId": connectorTransactionId,
        "amount": {  // Amount Information.
            "minorAmount": 1000,
            "currency": Currency.USD
        }
    };
}

function _buildHandleEventRequest(): types.IEventServiceHandleRequest {
    return {
        "merchantEventId": "probe_event_001",
        "requestDetails": {
            "method": HttpMethod.HTTP_METHOD_POST,  // HTTP method of the request (e.g., GET, POST).
            "uri": "https://example.com/webhook",  // URI of the request.
            "headers": {  // Headers of the HTTP request.
            },
            "body": new Uint8Array(Buffer.from("AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=", "utf-8"))  // Body of the HTTP request.
        }
    };
}

function _buildParseEventRequest(): types.IEventServiceParseRequest {
    return {
        "requestDetails": {
            "method": HttpMethod.HTTP_METHOD_POST,  // HTTP method of the request (e.g., GET, POST).
            "uri": "https://example.com/webhook",  // URI of the request.
            "headers": {  // Headers of the HTTP request.
            },
            "body": new Uint8Array(Buffer.from("AlipayID=&AlipayTradeNo=&amount=100&ATMAccBank=&ATMAccNo=&auth_code=777777&card4no=2222&card6no=431195&CheckMacValue=49B86FB26DB0DB69AB722DB4CD0692773A7A57A9A8236CBF624A8F3C545882C2&CustomField1=&CustomField2=&CustomField3=&CustomField4=&eci=0&ExecTimes=&Frequency=&gwsr=14810657&MerchantID=3002607&MerchantTradeNo=HSQrazoWHG6taAwta9Td&PayFrom=&PaymentDate=2026/11/30 23:13:12&PaymentNo=&PaymentType=Credit_CreditCard&PaymentTypeChargeFee=3&PeriodAmount=&PeriodType=&process_date=2026/11/30 23:13:12&red_dan=0&red_de_amt=0&red_ok_amt=0&red_yet=0&RtnCode=1&RtnMsg=paid&SimulatePaid=0&staed=0&stage=0&stast=0&StoreID=&TenpayTradeNo=&TotalSuccessAmount=&TotalSuccessTimes=&TradeAmt=100&TradeDate=2026/11/30 23:12:40&TradeNo=2611302312405648&WebATMAccBank=&WebATMAccNo=&WebATMBankName=", "utf-8"))  // Body of the HTTP request.
        }
    };
}

function _buildRefundRequest(connectorTransactionId: string): types.IPaymentServiceRefundRequest {
    return {
        "merchantRefundId": "probe_refund_001",  // Identification.
        "connectorTransactionId": connectorTransactionId,
        "paymentAmount": 1000,  // Amount Information.
        "refundAmount": {
            "minorAmount": 1000,
            "currency": Currency.TWD
        },
        "reason": "customer_request",  // Reason for the refund.
        "connectorFeatureData": {"value": "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"}  // Connector-specific metadata for the transaction.
    };
}

function _buildRefundGetRequest(): types.IRefundServiceGetRequest {
    return {
        "merchantRefundId": "probe_refund_001",  // Identification.
        "connectorTransactionId": "fdc6b67491bf140ce457",
        "refundId": "probe_refund_id_001",  // Deprecated.
        "connectorRefundId": "14815341-probe_refund_id_001",
        "refundAmount": {  // Amount Information.
            "minorAmount": 1000,
            "currency": Currency.TWD
        }
    };
}

function _buildVoidRequest(connectorTransactionId: string): types.IPaymentServiceVoidRequest {
    return {
        "merchantVoidId": "probe_void_001",  // Identification.
        "connectorTransactionId": connectorTransactionId,
        "connectorFeatureData": {"value": "{\"trade_no\":\"2612021114009298\",\"gwsr\":\"14815341\",\"trade_amt\":100}"}  // Connector-specific metadata for the transaction.
    };
}


// ANCHOR: scenario_functions
// Flow: PaymentService.Capture
async function capture(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const paymentClient = new PaymentClient(config);

    const captureResponse = await paymentClient.capture(_buildCaptureRequest('fdc6b67491bf140ce457'));

    return captureResponse;
}

// Flow: PaymentService.Get
async function get(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const paymentClient = new PaymentClient(config);

    const getResponse = await paymentClient.get(_buildGetRequest('fdc6b67491bf140ce457'));

    return getResponse;
}

// Flow: EventService.HandleEvent
async function handleEvent(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const eventClient = new EventClient(config);

    const handleResponse = await eventClient.handleEvent(_buildHandleEventRequest());

    return handleResponse;
}

// Flow: EventService.ParseEvent
async function parseEvent(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const eventClient = new EventClient(config);

    const parseResponse = await eventClient.parseEvent(_buildParseEventRequest());

    return parseResponse;
}

// Flow: PaymentService.Refund
async function refund(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const paymentClient = new PaymentClient(config);

    const refundResponse = await paymentClient.refund(_buildRefundRequest('fdc6b67491bf140ce457'));

    return refundResponse;
}

// Flow: RefundService.Get
async function refundGet(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const refundClient = new RefundClient(config);

    const refundResponse = await refundClient.refundGet(_buildRefundGetRequest());

    return refundResponse;
}

// Flow: PaymentService.Void
async function voidPayment(merchantTransactionId: string, config: types.IConnectorConfig = _defaultConfig) {
    const paymentClient = new PaymentClient(config);

    const voidResponse = await paymentClient.void(_buildVoidRequest('fdc6b67491bf140ce457'));

    return voidResponse;
}


// Export all process* functions for the smoke test
export {
    capture, get, handleEvent, parseEvent, refund, refundGet, voidPayment, _buildCaptureRequest, _buildGetRequest, _buildHandleEventRequest, _buildParseEventRequest, _buildRefundRequest, _buildRefundGetRequest, _buildVoidRequest
};

// CLI runner
if (require.main === module) {
    const scenario = process.argv[2] || 'checkout_autocapture';
    const key = 'process' + scenario.replace(/_([a-z])/g, (_, l) => l.toUpperCase()).replace(/^(.)/, c => c.toUpperCase());
    const fn = (globalThis as any)[key] || (exports as any)[key];
    if (!fn) {
        const available = Object.keys(exports).map(k =>
            k.replace(/^process/, '').replace(/([A-Z])/g, '_$1').toLowerCase().replace(/^_/, '')
        );
        console.error(`Unknown scenario: ${scenario}. Available: ${available.join(', ')}`);
        process.exit(1);
    }
    fn('order_001').catch(console.error);
}
