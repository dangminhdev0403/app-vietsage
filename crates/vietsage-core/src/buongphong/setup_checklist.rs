//! Room setup checklist defaults and JSON persistence helpers.
//!
//! Mirrors Flutter's `SetupChecklistStore` with all 16 default hotel room
//! setup items across 4 categories, plus JSON file / key-value persistence.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::CoreResult;

use super::models::{RoomSetupDraft, RoomSetupRecord, SetupProductModel};

/// Standard room setup checklist categories.
pub const SETUP_CATEGORIES: &[&str] = &[
    "Khăn & Đồ vải",
    "Phòng tắm & Đồ cá nhân",
    "Đồ uống & Minibar",
    "Tiện nghi phòng",
];

/// Returns the 16 default VietSage housekeeping setup products.
#[must_use]
pub fn default_products() -> Vec<SetupProductModel> {
    vec![
        // 1. Khăn & Đồ vải
        SetupProductModel {
            id: "towel_bath".to_owned(),
            name: "Khăn tắm lớn".to_owned(),
            category: "Khăn & Đồ vải".to_owned(),
            quantity: 2,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "towel_face".to_owned(),
            name: "Khăn mặt".to_owned(),
            category: "Khăn & Đồ vải".to_owned(),
            quantity: 2,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "bath_mat".to_owned(),
            name: "Thảm chân phòng tắm".to_owned(),
            category: "Khăn & Đồ vải".to_owned(),
            quantity: 1,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "bedding_set".to_owned(),
            name: "Ga giường & vỏ gối sạch".to_owned(),
            category: "Khăn & Đồ vải".to_owned(),
            quantity: 1,
            unit: "bộ".to_owned(),
            is_active: true,
        },
        // 2. Phòng tắm & Đồ cá nhân
        SetupProductModel {
            id: "toothbrush_kit".to_owned(),
            name: "Bàn chải & kem đánh răng".to_owned(),
            category: "Phòng tắm & Đồ cá nhân".to_owned(),
            quantity: 2,
            unit: "bộ".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "shampoo_bodywash".to_owned(),
            name: "Dầu gội & sữa tắm".to_owned(),
            category: "Phòng tắm & Đồ cá nhân".to_owned(),
            quantity: 2,
            unit: "chai".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "hand_soap".to_owned(),
            name: "Xà phòng rửa tay".to_owned(),
            category: "Phòng tắm & Đồ cá nhân".to_owned(),
            quantity: 1,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "comb_cap_cotton".to_owned(),
            name: "Lược, chụp tóc & tăm bông".to_owned(),
            category: "Phòng tắm & Đồ cá nhân".to_owned(),
            quantity: 1,
            unit: "bộ".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "toilet_paper".to_owned(),
            name: "Giấy vệ sinh".to_owned(),
            category: "Phòng tắm & Đồ cá nhân".to_owned(),
            quantity: 2,
            unit: "cuộn".to_owned(),
            is_active: true,
        },
        // 3. Đồ uống & Minibar
        SetupProductModel {
            id: "mineral_water".to_owned(),
            name: "Nước suối đóng chai".to_owned(),
            category: "Đồ uống & Minibar".to_owned(),
            quantity: 2,
            unit: "chai".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "tea_coffee".to_owned(),
            name: "Trà & cà phê hòa tan".to_owned(),
            category: "Đồ uống & Minibar".to_owned(),
            quantity: 2,
            unit: "gói".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "drinking_glasses".to_owned(),
            name: "Ly thủy tinh / tách uống nước".to_owned(),
            category: "Đồ uống & Minibar".to_owned(),
            quantity: 2,
            unit: "cái".to_owned(),
            is_active: true,
        },
        // 4. Tiện nghi phòng
        SetupProductModel {
            id: "slippers".to_owned(),
            name: "Dép đi trong phòng".to_owned(),
            category: "Tiện nghi phòng".to_owned(),
            quantity: 2,
            unit: "đôi".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "remote_controls".to_owned(),
            name: "Điều khiển TV & điều hòa".to_owned(),
            category: "Tiện nghi phòng".to_owned(),
            quantity: 2,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "hangers".to_owned(),
            name: "Móc treo quần áo".to_owned(),
            category: "Tiện nghi phòng".to_owned(),
            quantity: 4,
            unit: "cái".to_owned(),
            is_active: true,
        },
        SetupProductModel {
            id: "tissue_box".to_owned(),
            name: "Hộp khăn giấy để bàn".to_owned(),
            category: "Tiện nghi phòng".to_owned(),
            quantity: 1,
            unit: "hộp".to_owned(),
            is_active: true,
        },
    ]
}

/// Builds the persistence key for a hotel's setup products list.
#[must_use]
pub fn products_key(hotel_id: &str) -> String {
    format!("setup_products_{}", hotel_id.trim())
}

/// Builds the persistence key for a room's setup draft.
#[must_use]
pub fn draft_key(hotel_id: &str, room_id: &str) -> String {
    format!("setup_draft_{}_{}", hotel_id.trim(), room_id.trim())
}

/// Builds the persistence key for a room's latest completed setup record.
#[must_use]
pub fn record_key(hotel_id: &str, room_id: &str) -> String {
    format!("setup_record_{}_{}", hotel_id.trim(), room_id.trim())
}

/// Parses a JSON array of [`SetupProductModel`], falling back to [`default_products()`]
/// when `raw` is `None`, empty, invalid JSON, or an empty array.
#[must_use]
pub fn parse_products_json(raw: Option<&str>) -> Vec<SetupProductModel> {
    let Some(content) = raw.filter(|s| !s.trim().is_empty()) else {
        return default_products();
    };
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(content) {
        let parsed: Vec<SetupProductModel> = items
            .iter()
            .filter(|v| v.is_object())
            .map(SetupProductModel::from_json_value)
            .collect();
        if !parsed.is_empty() {
            return parsed;
        }
    }
    default_products()
}

/// Serializes a slice of [`SetupProductModel`] to JSON.
///
/// # Errors
///
/// Returns [`crate::error::CoreError::Json`] if serialization fails.
pub fn serialize_products_json(products: &[SetupProductModel]) -> CoreResult<String> {
    Ok(serde_json::to_string(products)?)
}

/// Parses a JSON string into a [`RoomSetupDraft`], falling back to an empty draft on error.
#[must_use]
pub fn parse_draft_json(raw: Option<&str>) -> RoomSetupDraft {
    let Some(content) = raw.filter(|s| !s.trim().is_empty()) else {
        return RoomSetupDraft::default();
    };
    match serde_json::from_str::<Value>(content) {
        Ok(val) if val.is_object() => RoomSetupDraft::from_json_value(&val),
        _ => RoomSetupDraft::default(),
    }
}

/// Serializes a [`RoomSetupDraft`] to JSON.
///
/// # Errors
///
/// Returns [`crate::error::CoreError::Json`] if serialization fails.
pub fn serialize_draft_json(draft: &RoomSetupDraft) -> CoreResult<String> {
    Ok(serde_json::to_string(draft)?)
}

/// Parses a JSON string into a [`RoomSetupRecord`], returning `None` if empty or invalid.
#[must_use]
pub fn parse_record_json(raw: Option<&str>) -> Option<RoomSetupRecord> {
    let content = raw.filter(|s| !s.trim().is_empty())?;
    match serde_json::from_str::<Value>(content) {
        Ok(val) if val.is_object() => Some(RoomSetupRecord::from_json_value(&val)),
        _ => None,
    }
}

/// Serializes a [`RoomSetupRecord`] to JSON.
///
/// # Errors
///
/// Returns [`crate::error::CoreError::Json`] if serialization fails.
pub fn serialize_record_json(record: &RoomSetupRecord) -> CoreResult<String> {
    Ok(serde_json::to_string(record)?)
}

/// Persistent JSON-backed store for hotel setup products, room drafts, and inspection records.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupChecklistStore {
    #[serde(default)]
    entries: BTreeMap<String, String>,
}

impl SetupChecklistStore {
    /// Creates a new empty [`SetupChecklistStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads a [`SetupChecklistStore`] from a JSON file, returning an empty store if the file does not exist.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Io`] or [`crate::error::CoreError::Json`] on read/parse failure.
    pub fn load_from_file(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path_ref = path.as_ref();
        if !path_ref.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(path_ref)?;
        if raw.trim().is_empty() {
            return Ok(Self::new());
        }
        Ok(serde_json::from_str(&raw)?)
    }

    /// Persists this [`SetupChecklistStore`] to a JSON file, creating parent directories if needed.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Io`] or [`crate::error::CoreError::Json`] on write failure.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> CoreResult<()> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let encoded = serde_json::to_string_pretty(self)?;
        fs::write(path_ref, encoded)?;
        Ok(())
    }

    /// Returns all configured setup products for `hotel_id` (or [`default_products()`] if none saved).
    #[must_use]
    pub fn get_products(&self, hotel_id: &str) -> Vec<SetupProductModel> {
        let key = products_key(hotel_id);
        parse_products_json(self.entries.get(&key).map(String::as_str))
    }

    /// Returns only active setup products for `hotel_id`.
    #[must_use]
    pub fn get_active_products(&self, hotel_id: &str) -> Vec<SetupProductModel> {
        self.get_products(hotel_id)
            .into_iter()
            .filter(|p| p.is_active)
            .collect()
    }

    /// Replaces the saved product list for `hotel_id`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn save_products(
        &mut self,
        hotel_id: &str,
        products: &[SetupProductModel],
    ) -> CoreResult<()> {
        let encoded = serialize_products_json(products)?;
        self.entries.insert(products_key(hotel_id), encoded);
        Ok(())
    }

    /// Appends a new product to `hotel_id`'s checklist.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn add_product(&mut self, hotel_id: &str, product: SetupProductModel) -> CoreResult<()> {
        let mut current = self.get_products(hotel_id);
        current.push(product);
        self.save_products(hotel_id, &current)
    }

    /// Updates an existing product matching `updated.id` in `hotel_id`'s checklist.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn update_product(&mut self, hotel_id: &str, updated: SetupProductModel) -> CoreResult<()> {
        let mut current = self.get_products(hotel_id);
        if let Some(slot) = current.iter_mut().find(|p| p.id == updated.id) {
            *slot = updated;
            self.save_products(hotel_id, &current)?;
        }
        Ok(())
    }

    /// Removes the product with `product_id` from `hotel_id`'s checklist.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn delete_product(&mut self, hotel_id: &str, product_id: &str) -> CoreResult<()> {
        let mut current = self.get_products(hotel_id);
        current.retain(|p| p.id != product_id);
        self.save_products(hotel_id, &current)
    }

    /// Clears custom products for `hotel_id`, reverting to [`default_products()`].
    pub fn reset_to_defaults(&mut self, hotel_id: &str) {
        self.entries.remove(&products_key(hotel_id));
    }

    /// Loads the saved [`RoomSetupDraft`] for `(hotel_id, room_id)`, or returns an empty draft.
    #[must_use]
    pub fn get_room_draft(&self, hotel_id: &str, room_id: &str) -> RoomSetupDraft {
        let key = draft_key(hotel_id, room_id);
        parse_draft_json(self.entries.get(&key).map(String::as_str))
    }

    /// Saves a [`RoomSetupDraft`] for `(hotel_id, room_id)`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn save_room_draft(
        &mut self,
        hotel_id: &str,
        room_id: &str,
        draft: &RoomSetupDraft,
    ) -> CoreResult<()> {
        let encoded = serialize_draft_json(draft)?;
        self.entries.insert(draft_key(hotel_id, room_id), encoded);
        Ok(())
    }

    /// Removes the saved draft for `(hotel_id, room_id)`.
    pub fn clear_room_draft(&mut self, hotel_id: &str, room_id: &str) {
        self.entries.remove(&draft_key(hotel_id, room_id));
    }

    /// Loads the latest completed [`RoomSetupRecord`] for `(hotel_id, room_id)`.
    #[must_use]
    pub fn get_latest_room_record(&self, hotel_id: &str, room_id: &str) -> Option<RoomSetupRecord> {
        let key = record_key(hotel_id, room_id);
        parse_record_json(self.entries.get(&key).map(String::as_str))
    }

    /// Saves a completed [`RoomSetupRecord`] for `hotel_id`.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::CoreError::Json`] if serialization fails.
    pub fn save_room_record(
        &mut self,
        hotel_id: &str,
        record: &RoomSetupRecord,
    ) -> CoreResult<()> {
        let encoded = serialize_record_json(record)?;
        self.entries
            .insert(record_key(hotel_id, &record.room_id), encoded);
        Ok(())
    }

    /// Removes the saved record for `(hotel_id, room_id)`.
    pub fn clear_room_record(&mut self, hotel_id: &str, room_id: &str) {
        self.entries.remove(&record_key(hotel_id, room_id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buongphong::models::{SetupItemCheckState, SetupItemStatus};

    #[test]
    fn default_products_has_sixteen_items_across_four_categories() {
        let products = default_products();
        assert_eq!(products.len(), 16);
        assert_eq!(SETUP_CATEGORIES.len(), 4);
        for p in &products {
            assert!(SETUP_CATEGORIES.contains(&p.category.as_str()));
            assert!(p.is_active);
            assert!(p.quantity > 0);
        }
    }

    #[test]
    fn store_crud_and_reset_to_defaults() {
        let mut store = SetupChecklistStore::new();
        assert_eq!(store.get_products("hotel-1").len(), 16);

        let custom = SetupProductModel {
            id: "kettle".to_owned(),
            name: "Ấm siêu tốc".to_owned(),
            category: "Đồ uống & Minibar".to_owned(),
            quantity: 1,
            unit: "cái".to_owned(),
            is_active: true,
        };
        assert!(store.add_product("hotel-1", custom).is_ok());
        assert_eq!(store.get_products("hotel-1").len(), 17);

        let deactivated = SetupProductModel {
            id: "kettle".to_owned(),
            name: "Ấm siêu tốc".to_owned(),
            category: "Đồ uống & Minibar".to_owned(),
            quantity: 1,
            unit: "cái".to_owned(),
            is_active: false,
        };
        assert!(store.update_product("hotel-1", deactivated).is_ok());
        assert_eq!(store.get_active_products("hotel-1").len(), 16);

        assert!(store.delete_product("hotel-1", "kettle").is_ok());
        assert_eq!(store.get_products("hotel-1").len(), 16);

        store.reset_to_defaults("hotel-1");
        assert_eq!(store.get_products("hotel-1").len(), 16);
    }

    #[test]
    fn store_draft_record_and_file_roundtrip() {
        let mut store = SetupChecklistStore::new();

        let mut draft = RoomSetupDraft::default();
        draft.checks.insert(
            "towel_bath".to_owned(),
            SetupItemCheckState {
                product_id: "towel_bath".to_owned(),
                status: SetupItemStatus::Ok,
                note: String::new(),
            },
        );
        draft.note = "Đã kiểm tra khăn".to_owned();
        assert!(store.save_room_draft("h1", "r101", &draft).is_ok());

        let record = RoomSetupRecord {
            room_id: "r101".to_owned(),
            room_number: "101".to_owned(),
            checked_by: "Lan".to_owned(),
            checked_at: "2026-04-01T08:00:00Z".to_owned(),
            total_items: 16,
            ok_count: 15,
            missing_count: 1,
            missing_items: vec!["Khăn mặt".to_owned()],
            note: "Thiếu 1 khăn mặt".to_owned(),
        };
        assert!(store.save_room_record("h1", &record).is_ok());

        let tmp_path = std::env::temp_dir().join(format!(
            "vietsage_setup_checklist_{}.json",
            uuid::Uuid::new_v4()
        ));
        assert!(store.save_to_file(&tmp_path).is_ok());

        let loaded = SetupChecklistStore::load_from_file(&tmp_path);
        let _ = fs::remove_file(&tmp_path);

        assert!(loaded.is_ok());
        if let Ok(loaded_store) = loaded {
            assert_eq!(loaded_store.get_room_draft("h1", "r101"), draft);
            assert_eq!(loaded_store.get_latest_room_record("h1", "r101"), Some(record));
        }
    }
}
