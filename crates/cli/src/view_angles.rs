use crate::CliError;

pub(crate) fn validate_unique(views: &[f32]) -> Result<(), CliError> {
    for (index, yaw) in views.iter().enumerate() {
        // Compare parsed angles so equivalent spellings cannot reuse one output path.
        if views[..index].contains(yaw) {
            return Err(CliError::input(format!(
                "INVALID_RENDER_OPTIONS: duplicate view angle '{yaw}'"
            )));
        }
    }
    Ok(())
}
