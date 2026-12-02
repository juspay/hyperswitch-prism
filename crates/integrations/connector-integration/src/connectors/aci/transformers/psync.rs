use super::*;

impl GetCaptureMethod for PaymentsSyncData {
    fn get_capture_method(&self) -> Option<common_enums::CaptureMethod> {
        self.capture_method
    }
}
