#[path = "../../../builtins/atlassian/adapter/mod.rs"]
pub(crate) mod atlassian;
#[path = "../../../builtins/linear/adapter/mod.rs"]
pub(crate) mod linear;
#[path = "../../../builtins/notion/adapter/mod.rs"]
pub(crate) mod notion;

#[cfg(test)]
mod broker_tests;
#[cfg(test)]
mod setup_fixture;
