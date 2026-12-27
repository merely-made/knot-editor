use super::{GraphViewport, RecipeScenePresentation};

pub(super) fn zoom(
    presentation: &mut RecipeScenePresentation,
    factor: f32,
    anchor: Option<(f32, f32)>,
) -> Result<(), String> {
    if !factor.is_finite() || factor <= 0.0 {
        return Err("Scene zoom factor must be finite and positive.".into());
    }
    let zoom = (f64::from(presentation.zoom) * f64::from(factor)).clamp(0.25, 4.0) as f32;
    if let Some(anchor) = anchor {
        if !anchor.0.is_finite() || !anchor.1.is_finite() {
            return Err("Scene zoom anchor must be finite.".into());
        }
        let mut view = GraphViewport {
            pan: (presentation.pan_x, presentation.pan_y),
            zoom: presentation.zoom,
        };
        view.zoom_about(anchor, zoom);
        presentation.pan_x = view.pan.0.clamp(-4.0, 4.0);
        presentation.pan_y = view.pan.1.clamp(-4.0, 4.0);
    }
    presentation.zoom = zoom;
    Ok(())
}

#[test]
fn wheel_uses_the_accepted_zoom_and_the_controls_keep_their_pan() {
    let mut scene = RecipeScenePresentation {
        pan_x: 0.1,
        pan_y: 0.2,
        ..Default::default()
    };
    let anchor = Some((0.8, 0.3));
    zoom(&mut scene, 10., anchor).unwrap();
    assert_eq!(scene.zoom, 4.);
    assert!((scene.pan_x + 0.5).abs() < 1e-6);
    assert!((scene.pan_y - 1.4).abs() < 1e-6);
    zoom(&mut scene, 0.001, anchor).unwrap();
    assert_eq!(scene.zoom, 0.25);
    assert!((scene.pan_x - 0.25).abs() < 1e-6);
    assert!((scene.pan_y + 0.1).abs() < 1e-6);
    let before = (scene.pan_x, scene.pan_y);
    zoom(&mut scene, 2., None).unwrap();
    assert_eq!(before, (scene.pan_x, scene.pan_y));
    assert!(zoom(&mut scene, 2., Some((f32::NAN, 0.))).is_err());
    assert_eq!(scene.zoom, 0.5);
}
