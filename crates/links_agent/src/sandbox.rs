#[derive(Clone, Copy, Debug)]
pub enum SandboxMode {
    Disabled,
    Enabled,
}

pub fn is_supported() -> bool {
    false
}
