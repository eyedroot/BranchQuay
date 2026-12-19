use rune::WindowPlacement;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub(crate) struct Frame {
    position: (i32, i32),
    content_size: (u32, u32),
    scale: f64,
}

impl Frame {
    pub fn capture(window: WindowPlacement) -> Option<Self> {
        if window.minimized || window.full_screen || window.maximized {
            return None;
        }
        let frame = Self {
            position: window.position,
            content_size: window.content_size,
            scale: window.scale,
        };
        frame.valid().then_some(frame)
    }

    fn valid(&self) -> bool {
        let (width, height) = self.content_size;
        (0.5..=8.).contains(&self.scale)
            && (820.0..=16384.0).contains(&(f64::from(width) / self.scale))
            && (590.0..=16384.0).contains(&(f64::from(height) / self.scale))
    }

    pub fn restore(self) -> Option<WindowPlacement> {
        self.valid().then_some(WindowPlacement {
            position: self.position,
            content_size: self.content_size,
            scale: self.scale,
            ..WindowPlacement::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_window_on_left_display_at_its_original_scale() {
        let placement = WindowPlacement {
            position: (-2620, 84),
            content_size: (2020, 1380),
            scale: 2.,
            ..Default::default()
        };
        let saved = serde_json::to_string(&Frame::capture(placement).unwrap()).unwrap();
        let frame: Frame = serde_json::from_str(&saved).unwrap();
        let restored = frame.restore().unwrap();
        assert_eq!(restored.logical_position(), (-1310., 42.));
        assert_eq!(restored.logical_content_size(), (1010., 690.));
        assert!(
            Frame::capture(WindowPlacement {
                minimized: true,
                ..placement
            })
            .is_none()
        );
        assert!(
            Frame::capture(WindowPlacement {
                full_screen: true,
                ..placement
            })
            .is_none()
        );
        assert!(Frame { scale: 0., ..frame }.restore().is_none());
        assert!(
            Frame {
                content_size: (1, 0),
                ..frame
            }
            .restore()
            .is_none()
        );
    }
}
