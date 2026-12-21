//! The layers the binary runs, held to a start: what the daemon makes of them once its store is
//! open, so a daemon that won't start with them fails here, not first under a real one.

#[test]
fn starts_with_the_layers_it_ships() {
    assert_eq!(
        bazhen_daemon::testing::try_start_layers(&crate::LAYERS).map_err(|err| err.to_string()),
        Ok(())
    );
}
