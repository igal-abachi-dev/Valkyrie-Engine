//! What a picture is asked to show and what comes back. These need no card.

use crate::Image;

/// What a picture shows.
///
/// ```
/// assert_eq!(valkyrie_render::Look::default(), valkyrie_render::Look::Lit);
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Look {
    /// Each thing in its colour, lit by one sun from above, with a plain sky.
    #[default]
    Lit,
    /// Distance along the view: white at 1 m and nearer, black at 1000 m and farther, sky black.
    Depth,
    /// The way surfaces face in the world, x y z as red green blue: 128 for none, 1 and 255 for
    /// wholly against and along the axis.
    Normal,
    /// A colour of its own for each thing, the same from picture to picture.
    Object,
    /// Lit, with the edges of the triangles drawn dark.
    Wireframe,
    /// What collides instead of what is seen. The renderer lights it as [`Look::Lit`]; the
    /// engine chooses what is in it.
    Collision,
}

/// A finished picture, with what each of its pixels shows.
///
/// ```no_run
/// # fn show(capture: valkyrie_render::Capture) {
/// let (x, y) = (capture.image.width / 2, capture.image.height / 2);
/// if let Some((instance, distance)) = capture.at(x, y) {
///     println!("instance {instance}, {distance} m along the view");
/// }
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Capture {
    /// The picture, RGBA8.
    pub image: Image,
    /// For each pixel, row by row from the top left: 1 + the instance's place in the list that
    /// was drawn, or 0 for sky.
    pub ids: Vec<u32>,
    /// For each pixel, how far along the view in m, or 0 for sky.
    pub distance: Vec<f32>,
}

impl Capture {
    /// The instance's place in the list and its distance at a pixel; none for sky and outside.
    ///
    /// ```no_run
    /// # fn show(capture: valkyrie_render::Capture) {
    /// assert!(capture.at(u32::MAX, 0).is_none());
    /// # }
    /// ```
    pub fn at(&self, x: u32, y: u32) -> Option<(usize, f32)> {
        if x >= self.image.width || y >= self.image.height {
            return None;
        }
        let pixel = y as usize * self.image.width as usize + x as usize;
        let id = self.ids[pixel];
        (id != 0).then(|| (id as usize - 1, self.distance[pixel]))
    }
}
