use uuid::Uuid;

/// Ids are `UUIDv7`, made here so that they are known before the row is written.
macro_rules! id {
    ($($name:ident),+) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            #[must_use]
            pub fn generate() -> Self {
                Self(Uuid::now_v7())
            }

            #[must_use]
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            #[must_use]
            pub const fn as_uuid(&self) -> &Uuid {
                &self.0
            }
        }
    )+};
}

id!(
    AccountId,
    BusinessId,
    ContractId,
    DocumentId,
    PurposeId,
    TransactionId
);
