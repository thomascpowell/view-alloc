use anyhow::Result;

use crate::model::types::Profile;

/**
 * Interactive viewer for a finished Profile.
 * */

pub fn show(profile: &Profile) -> Result<()> {
    // TODO
    println!("{profile}");
    Ok(())
}
