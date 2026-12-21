use rustical_store::auth::Principal;

/// Required by the base layout
pub trait DefaultLayoutData {
    fn get_user(&self) -> Option<&Principal>;
}
