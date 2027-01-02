//! Device and partition metadata are private to the plan. Receipts only store digests.
use super::*;

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Layout {
    pub kind: String,
    pub size: u64,
    pub volume_uuid: String,
    pub offset: u64,
    pub scheme: String,
    pub partition_uuid: Option<String>,
}

#[derive(Clone, Serialize, PartialEq, Eq)]
pub(super) struct Target {
    pub id: String,
    pub model: String,
    pub volume: String,
    pub bytes: u64,
    pub device: u64,
    pub attachment: u64,
    pub whole: String,
    pub partition: String,
    pub mount: PathBuf,
    pub port: String,
    pub layout: Layout,
}

impl Target {
    // Keep the original field order for v1 receipts. Only discovery supplies a
    // live attachment. A historical registry number never selects a disk.
    pub fn attachment_id(&self, registry: u64) -> Result<String> {
        let l = &self.layout;
        let digest = hash(&serde_json::to_vec(&(
            &self.whole,
            &self.partition,
            &l.kind,
            l.size,
            &l.volume_uuid,
            l.offset,
            &self.port,
            &l.scheme,
            registry,
            self.device,
            self.bytes,
            &self.volume,
            &self.model,
        ))?);
        Ok(digest[..20].to_string())
    }

    // Only GPT volumes with a partition UUID can be reviewed across sessions.
    // Neither a FAT volume serial nor a BSD disk number is sufficient.
    pub fn volume_binding(&self) -> Result<Option<String>> {
        let Some(uuid) = &self.layout.partition_uuid else {
            return Ok(None);
        };
        if self.layout.scheme != "GUID_partition_scheme"
            || uuid.len() != 36
            || !uuid.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
            || uuid == "00000000-0000-0000-0000-000000000000"
        {
            return Ok(None);
        }
        Ok(Some(hash(&serde_json::to_vec(&(
            &self.model,
            &self.volume,
            self.bytes,
            &self.layout,
        ))?)))
    }
}

#[derive(Clone, Copy)]
pub struct Activation<'a> {
    pub previous: &'a str,
    pub reconnected: bool,
    pub legacy_attachment: Option<&'a str>,
}

impl Activation<'_> {
    pub(super) fn check(&self, t: &Target, original: &serde_json::Value) -> Result<()> {
        let old = original["target"]
            .as_str()
            .context("Missing original target")?;
        ensure!(
            old.len() == 20
                && old.bytes().all(|b| b.is_ascii_hexdigit())
                && original["operation_id"] == self.previous
                && original["operation"] == "Create Windows USB"
                && original["outcome"] == "Failed"
                && original["read_back_verified"] == false
                && original["write_complete"] == false
                && original["staged"] == true
                && original["moved"] == serde_json::json!([])
                && original["activated"] == serde_json::json!([])
                && original["capacity"] == t.bytes
                && original["sector"] == 512,
            "REFUSED: need a failed stage with no activation or moves"
        );
        ensure!(
            self.reconnected == (old != t.id),
            "REFUSED: review the current attachment and request a fresh plan if reconnected"
        );
        if let Some(recorded) = original.get("volume_sha256") {
            ensure!(
                self.legacy_attachment.is_none(),
                "REFUSED: unexpected legacy evidence"
            );
            if self.reconnected || !recorded.is_null() {
                let current = t
                    .volume_binding()?
                    .context("REFUSED: need a GPT partition identity")?;
                ensure!(recorded == &current, "REFUSED: different GPT volume");
            }
        } else if self.reconnected {
            // A pre-binding receipt covers all layout fields except the GPT UUID.
            // Require independent records of the earlier UUID and registry ID.
            // The port, BSD names, device number and all other fields must match.
            let (prior, uuid) = self
                .legacy_attachment
                .and_then(|v| v.split_once(':'))
                .context("REFUSED: need recorded registry ID and GPT partition UUID")?;
            let prior = prior
                .parse::<u64>()
                .context("Invalid historical registry ID")?;
            ensure!(
                prior != 0
                    && prior != t.attachment
                    && t.volume_binding()?.is_some()
                    && t.layout.partition_uuid.as_deref() == Some(uuid)
                    && t.attachment_id(prior)? == old,
                "REFUSED: prior connection does not match this USB volume"
            );
        } else {
            ensure!(
                self.legacy_attachment.is_none(),
                "REFUSED: unexpected legacy evidence"
            );
        }
        Ok(())
    }
}

pub(super) fn check_source(
    original: &serde_json::Value,
    bytes: u64,
    hashes: &BTreeMap<String, String>,
) -> Result<()> {
    ensure!(
        original["written"] == bytes && original["manifest"] == serde_json::json!(hashes),
        "REFUSED: staged installer requires the original source"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const UUID: &str = "10000000-1000-1000-1000-100000000000";
    #[test]
    fn changed_source_cannot_activate_a_stage() -> Result<()> {
        let mut files = BTreeMap::from([("setup.exe".to_string(), hash(b"old"))]);
        let receipt = json!({"written":3, "manifest":files});
        check_source(&receipt, 3, &files)?;
        assert!(check_source(&receipt, 2, &files).is_err());
        files.insert("setup.exe".into(), hash(b"new"));
        assert!(check_source(&receipt, 3, &files).is_err());
        files.clear();
        assert!(check_source(&receipt, 3, &files).is_err());
        Ok(())
    }

    fn target() -> Result<Target> {
        let mut t = Target {
            id: String::new(),
            model: "Example".into(),
            volume: "TEST".into(),
            bytes: 10000,
            device: 5,
            attachment: 99,
            whole: "disk8".into(),
            partition: "disk8s1".into(),
            mount: "/Volumes/TEST".into(),
            port: "example-port".into(),
            layout: Layout {
                kind: "Microsoft Basic Data".into(),
                size: 9000,
                volume_uuid: "vol".into(),
                offset: 512,
                scheme: "GUID_partition_scheme".into(),
                partition_uuid: Some(UUID.into()),
            },
        };
        t.id = t.attachment_id(t.attachment)?;
        Ok(t)
    }
    fn receipt(t: &Target) -> serde_json::Value {
        json!({"operation_id":"old","operation":"Create Windows USB","outcome":"Failed",
            "read_back_verified":false,"write_complete":false,"staged":true,"moved":[],"activated":[],
            "capacity":t.bytes,"sector":512,"target":t.id})
    }
    #[test]
    fn review_requires_explicit_reconnection_and_gpt_match() -> Result<()> {
        let mut t = target()?;
        let mut r = receipt(&t);
        r["volume_sha256"] = json!(t.volume_binding()?);
        let mut a = Activation {
            previous: "old",
            reconnected: false,
            legacy_attachment: None,
        };
        a.check(&t, &r)?;
        t.attachment += 1;
        t.whole = "disk9".into();
        t.partition = "disk9s1".into();
        t.id = t.attachment_id(t.attachment)?;
        assert!(a.check(&t, &r).is_err());
        a.reconnected = true;
        a.check(&t, &r)?;
        for i in 0..6 {
            let mut bad = t.clone();
            match i {
                0 => bad.layout.volume_uuid.push('x'),
                1 => bad.layout.partition_uuid = None,
                2 => bad.layout.offset += 1,
                3 => bad.model.push('x'),
                4 => bad.layout.scheme = "FDisk_partition_scheme".into(),
                _ => bad.layout.partition_uuid = Some(UUID.replace('1', "2")),
            }
            assert!(a.check(&bad, &r).is_err());
        }
        a.legacy_attachment = Some("99:invalid");
        assert!(a.check(&t, &r).is_err());
        a.legacy_attachment = None;
        r["moved"] = json!(["efi"]);
        assert!(a.check(&t, &r).is_err());
        Ok(())
    }
    #[test]
    fn legacy_receipt_only_allows_the_registry_number_to_change() -> Result<()> {
        let mut t = target()?;
        let r = receipt(&t);
        let mut a = Activation {
            previous: "old",
            reconnected: false,
            legacy_attachment: None,
        };
        a.check(&t, &r)?;
        t.attachment += 1;
        t.id = t.attachment_id(t.attachment)?;
        assert!(a.check(&t, &r).is_err());
        a.reconnected = true;
        assert!(a.check(&t, &r).is_err());
        let proof = format!("99:{UUID}");
        a.legacy_attachment = Some(&proof);
        a.check(&t, &r)?;
        for i in 0..5 {
            let mut bad = t.clone();
            match i {
                0 => bad.layout.volume_uuid.push('x'),
                1 => bad.port.push('x'),
                2 => bad.device += 1,
                3 => bad.layout.partition_uuid = Some(UUID.replace('1', "2")),
                _ => bad.layout.size += 1,
            }
            assert!(a.check(&bad, &r).is_err());
        }
        let wrong = format!("98:{UUID}");
        a.legacy_attachment = Some(&wrong);
        assert!(a.check(&t, &r).is_err());
        Ok(())
    }
}
