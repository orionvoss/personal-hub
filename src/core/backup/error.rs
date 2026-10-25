// Do not expose database values, malformed JSON contents or credential digests in errors.
pub(super) trait Context<T> {
    fn context(self, message: &'static str) -> Result<T, String>;
}
impl<T, E> Context<T> for Result<T, E> {
    fn context(self, message: &'static str) -> Result<T, String> {
        self.map_err(|_| message.to_owned())
    }
}
