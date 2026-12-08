//! Plays sound effects requested through [`Sfx`](super::Sfx) messages.

use super::Sfx;
use bevy::{prelude::*, ui_widgets::Activate};

/// Plays one-shot sounds for every [`Sfx`] message, and a click for every button press.
pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, play_sfx).add_observer(
            |_: On<Activate>, mut sfx: MessageWriter<Sfx>| {
                sfx.write(Sfx::Click);
            },
        );
    }
}

/// The asset path of the sound for an effect.
fn sound_path(sfx: Sfx) -> &'static str {
    match sfx {
        Sfx::Click => "audio/click.ogg",
        Sfx::Place => "audio/place.ogg",
        Sfx::Remove => "audio/remove.ogg",
        Sfx::Error => "audio/error.ogg",
        Sfx::Measure => "audio/measure.ogg",
        Sfx::Success => "audio/success.ogg",
    }
}

fn play_sfx(mut reader: MessageReader<Sfx>, mut commands: Commands, assets: Res<AssetServer>) {
    for sfx in reader.read() {
        commands.spawn((
            AudioPlayer::new(assets.load(sound_path(*sfx))),
            PlaybackSettings::DESPAWN,
        ));
    }
}
