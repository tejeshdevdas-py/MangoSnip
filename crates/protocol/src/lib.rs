//! A rendered image has no monitor metadata or undo history.
#[derive(Debug)]
pub struct RenderedPng(Vec<u8>);
impl RenderedPng {
    pub fn from_encoded(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}
