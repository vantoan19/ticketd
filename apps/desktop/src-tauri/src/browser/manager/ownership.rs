//! Which owner each tab and sign-in window belongs to.

use std::collections::HashMap;

use super::model::BrowserOwner;

/// Pure in-memory ownership index used by manager state and unit tests without OS webviews.
#[derive(Default)]
pub(crate) struct BrowserOwnershipIndex {
    tabs: HashMap<String, BrowserOwner>,
    signin_windows: HashMap<String, BrowserOwner>,
}

impl BrowserOwnershipIndex {
    pub(crate) fn register_tab(&mut self, tab_id: &str, owner: BrowserOwner) {
        self.tabs.insert(tab_id.to_owned(), owner);
    }

    pub(crate) fn register_signin(&mut self, label: &str, owner: BrowserOwner) {
        self.signin_windows.insert(label.to_owned(), owner);
    }

    pub(crate) fn remove_tab(&mut self, tab_id: &str) -> bool {
        self.tabs.remove(tab_id).is_some()
    }

    pub(crate) fn remove_signin(&mut self, label: &str) -> bool {
        self.signin_windows.remove(label).is_some()
    }

    pub(crate) fn close_owner(&mut self, owner: &BrowserOwner) -> (Vec<String>, Vec<String>) {
        let owner_key = owner.key();
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .filter(|(_, entry_owner)| entry_owner.key() == owner_key)
            .map(|(tab_id, _)| tab_id.clone())
            .collect();
        for tab_id in &tabs {
            self.tabs.remove(tab_id);
        }

        let signins: Vec<String> = self
            .signin_windows
            .iter()
            .filter(|(_, entry_owner)| entry_owner.key() == owner_key)
            .map(|(label, _)| label.clone())
            .collect();
        for label in &signins {
            self.signin_windows.remove(label);
        }

        (tabs, signins)
    }

    pub(crate) fn clear_all(&mut self) -> (Vec<String>, Vec<String>) {
        let tabs = self.tabs.keys().cloned().collect();
        let signins = self.signin_windows.keys().cloned().collect();
        self.tabs.clear();
        self.signin_windows.clear();
        (tabs, signins)
    }
}
