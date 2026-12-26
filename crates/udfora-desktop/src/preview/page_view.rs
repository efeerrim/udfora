//! The pane that shows one page: drawing, scrolling, dragging and turning pages with the wheel.
//!
//! The scroll position belongs to the application as a pair of fractions, so two panes next to
//! each other always show the same part of their pages.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{self, Renderer as _, Shaping, Wrapping};
use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, image, mouse};
use iced::keyboard::{self, key};
use iced::{
    Border, Color, Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector,
    alignment, touch, window,
};
use udfora_document::BorderStyle;
use udfora_render::DifferenceRegion;

use super::PAGE_MARGIN;
use super::document::{Drawing, PageContent};
use super::fonts::installed_font;
use super::layout::{Area, LineItem, PageScene, SceneItem};

const LINE_STEP: f32 = 60.0;
/// How far the wheel has to go beyond the edge of a page before the page turns.
const TURN_DISTANCE: f32 = 90.0;
const MAX_DASHES: f32 = 400.0;

/// Scroll position as fractions of the hidden part, `0.0..=1.0` on both axes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pan {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaneEvent {
    Resized(Size),
    Panned(Pan),
    Turned { forward: bool },
    Zoomed { larger: bool },
}

#[derive(Debug, Clone, Copy)]
pub struct PaneColors {
    pub backdrop: Color,
    pub page_edge: Color,
    pub thumb: Color,
    pub focus: Color,
    /// Drawn on white paper in both themes.
    pub placeholder: Color,
    pub difference: Color,
}

pub struct PageView<'a, Message> {
    page: Size,
    content: Option<&'a PageContent>,
    placeholder: &'a str,
    differences: &'a [DifferenceRegion],
    pan: Pan,
    colors: PaneColors,
    on_event: Box<dyn Fn(PaneEvent) -> Message + 'a>,
}

impl<'a, Message> PageView<'a, Message> {
    pub fn new(
        page: Size,
        content: Option<&'a PageContent>,
        pan: Pan,
        colors: PaneColors,
        on_event: impl Fn(PaneEvent) -> Message + 'a,
    ) -> Self {
        Self {
            page,
            content,
            placeholder: "",
            differences: &[],
            pan,
            colors,
            on_event: Box::new(on_event),
        }
    }

    /// Text on the empty sheet while there is no drawing yet.
    pub fn placeholder(mut self, text: &'a str) -> Self {
        self.placeholder = text;
        self
    }

    pub fn differences(mut self, regions: &'a [DifferenceRegion]) -> Self {
        self.differences = regions;
        self
    }

    fn page_bounds(&self, pane: Rectangle) -> Rectangle {
        let position = |room: f32, length: f32, fraction: f32| {
            let hidden = hidden_length(room, length);
            if hidden > 0.0 {
                PAGE_MARGIN - hidden * fraction.clamp(0.0, 1.0)
            } else {
                (room - length) / 2.0
            }
        };
        Rectangle::new(
            Point::new(
                (pane.x + position(pane.width, self.page.width, self.pan.x)).round(),
                (pane.y + position(pane.height, self.page.height, self.pan.y)).round(),
            ),
            self.page,
        )
    }

    fn hidden(&self, pane: Size) -> Vector {
        Vector::new(
            hidden_length(pane.width, self.page.width),
            hidden_length(pane.height, self.page.height),
        )
    }

    /// The scroll position after moving the view by `distance` logical pixels.
    fn moved(&self, pane: Size, distance: Vector) -> Pan {
        let hidden = self.hidden(pane);
        let axis = |fraction: f32, hidden: f32, distance: f32| {
            if hidden > 0.0 {
                (fraction + distance / hidden).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Pan {
            x: axis(self.pan.x, hidden.x, distance.x),
            y: axis(self.pan.y, hidden.y, distance.y),
        }
    }

    fn scroll(
        &self,
        state: &mut State,
        pane: Size,
        distance: Vector,
        shell: &mut Shell<'_, Message>,
    ) {
        let pan = self.moved(pane, distance);
        if pan != self.pan {
            state.beyond_edge = 0.0;
            shell.publish((self.on_event)(PaneEvent::Panned(pan)));
            return;
        }
        if distance.y == 0.0 {
            return;
        }
        if state.beyond_edge.signum() != distance.y.signum() {
            state.beyond_edge = 0.0;
        }
        state.beyond_edge += distance.y;
        if state.beyond_edge.abs() >= TURN_DISTANCE {
            state.beyond_edge = 0.0;
            shell.publish((self.on_event)(PaneEvent::Turned {
                forward: distance.y > 0.0,
            }));
        }
    }
}

fn hidden_length(room: f32, length: f32) -> f32 {
    let hidden = length + 2.0 * PAGE_MARGIN - room;
    // Rounding the page to whole pixels must not make a fitted page scrollable.
    if hidden > 1.0 { hidden } else { 0.0 }
}

#[derive(Debug, Default)]
struct State {
    reported_size: Option<Size>,
    modifiers: keyboard::Modifiers,
    /// Last pointer position while the page is being dragged.
    drag: Option<Point>,
    beyond_edge: f32,
    focused: bool,
    /// Focus that arrived by keyboard gets a ring, a click does not.
    focus_visible: bool,
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.focus_visible = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.focus_visible = false;
    }
}

impl<Message> Widget<Message, Theme, Renderer> for PageView<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<State>());
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        match event {
            Event::Window(window::Event::RedrawRequested(_)) => {
                if state.reported_size != Some(bounds.size()) {
                    state.reported_size = Some(bounds.size());
                    shell.publish((self.on_event)(PaneEvent::Resized(bounds.size())));
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                if state.focused && modifiers.is_empty() =>
            {
                let distance = match key.as_ref() {
                    keyboard::Key::Named(key::Named::ArrowUp) => Vector::new(0.0, -LINE_STEP),
                    keyboard::Key::Named(key::Named::ArrowDown) => Vector::new(0.0, LINE_STEP),
                    keyboard::Key::Named(key::Named::ArrowLeft) => Vector::new(-LINE_STEP, 0.0),
                    keyboard::Key::Named(key::Named::ArrowRight) => Vector::new(LINE_STEP, 0.0),
                    keyboard::Key::Named(key::Named::Space) => {
                        Vector::new(0.0, 0.9 * bounds.height)
                    }
                    _ => return,
                };
                self.scroll(state, bounds.size(), distance, shell);
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let mut distance = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => Vector::new(x, y) * -LINE_STEP,
                    mouse::ScrollDelta::Pixels { x, y } => Vector::new(-x, -y),
                };
                shell.capture_event();
                if state.modifiers.command() {
                    if distance.y != 0.0 {
                        shell.publish((self.on_event)(PaneEvent::Zoomed {
                            larger: distance.y < 0.0,
                        }));
                    }
                    return;
                }
                if state.modifiers.shift() && distance.x == 0.0 {
                    distance = Vector::new(distance.y, 0.0);
                }
                self.scroll(state, bounds.size(), distance, shell);
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                state.focus_visible = false;
                state.focused = cursor.is_over(bounds);
                state.drag = cursor.position_over(bounds);
                if state.drag.is_some() {
                    shell.capture_event();
                }
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
                if state.drag.take().is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if let (Some(last), Some(now)) = (state.drag, cursor.position()) {
                    let pan = self.moved(bounds.size(), last - now);
                    if pan != self.pan {
                        state.drag = Some(now);
                        shell.publish((self.on_event)(PaneEvent::Panned(pan)));
                    }
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let hidden = self.hidden(layout.bounds().size());
        if hidden == Vector::ZERO {
            mouse::Interaction::None
        } else if tree.state.downcast_ref::<State>().drag.is_some() {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        fill(renderer, bounds, self.colors.backdrop);
        let page = self.page_bounds(bounds);
        renderer.with_layer(clip, |renderer| {
            fill(renderer, page.expand(1.0), self.colors.page_edge);
            fill(renderer, page, Color::WHITE);
            match self.content.map(|c| &c.drawing) {
                Some(Drawing::Raster {
                    width,
                    height,
                    tiles,
                }) => {
                    let scale = Vector::new(page.width / width, page.height / height);
                    for tile in tiles {
                        let area = Rectangle {
                            x: page.x + tile.x * scale.x,
                            y: page.y + tile.y * scale.y,
                            width: tile.width * scale.x,
                            height: tile.height * scale.y,
                        };
                        draw_image(renderer, &tile.handle, area, clip);
                    }
                }
                Some(Drawing::Scene { scene, images }) => {
                    draw_scene(
                        renderer,
                        scene,
                        page,
                        clip,
                        self.colors.placeholder,
                        |r, i, a| match images.get(&i) {
                            Some(handle) => draw_image(r, handle, a, clip),
                            None => outline(r, a, self.colors.placeholder, 1.0),
                        },
                    );
                }
                None => {
                    if let Some(visible) = page.intersection(&clip) {
                        draw_placeholder(renderer, self.placeholder, visible, self.colors, clip);
                    }
                }
            }
        });
        renderer.with_layer(clip, |renderer| {
            for region in self.differences {
                let area = Rectangle {
                    x: page.x + region.x * page.width,
                    y: page.y + region.y * page.height,
                    width: region.width * page.width,
                    height: region.height * page.height,
                };
                outline(renderer, area.expand(2.0), self.colors.difference, 2.0);
            }
            draw_thumbs(renderer, bounds, self.page, self.pan, self.colors.thumb);
            if tree.state.downcast_ref::<State>().focus_visible {
                outline(renderer, bounds, self.colors.focus, 2.0);
            }
        });
    }
}

impl<'a, Message: 'a> From<PageView<'a, Message>> for Element<'a, Message> {
    fn from(view: PageView<'a, Message>) -> Self {
        Element::new(view)
    }
}

fn fill(renderer: &mut Renderer, bounds: Rectangle, color: Color) {
    renderer.fill_quad(
        Quad {
            bounds,
            ..Quad::default()
        },
        color,
    );
}

fn outline(renderer: &mut Renderer, bounds: Rectangle, color: Color, width: f32) {
    renderer.fill_quad(
        Quad {
            bounds,
            border: Border {
                color,
                width,
                radius: 0.0.into(),
            },
            ..Quad::default()
        },
        Color::TRANSPARENT,
    );
}

fn draw_image(renderer: &mut Renderer, handle: &image::Handle, area: Rectangle, clip: Rectangle) {
    if area.intersection(&clip).is_some() {
        image::Renderer::draw_image(renderer, image::Image::new(handle.clone()), area, clip);
    }
}

fn draw_placeholder(
    renderer: &mut Renderer,
    content: &str,
    area: Rectangle,
    colors: PaneColors,
    clip: Rectangle,
) {
    renderer.fill_text(
        text::Text {
            content: content.to_owned(),
            bounds: Size::new((area.width - 32.0).max(40.0), area.height),
            size: Pixels(13.0),
            line_height: text::LineHeight::default(),
            font: renderer.default_font(),
            align_x: text::Alignment::Center,
            align_y: alignment::Vertical::Center,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::Word,
        },
        area.center(),
        colors.placeholder,
        clip,
    );
}

/// Shows how much of the page is outside the pane. The wheel and dragging move it.
fn draw_thumbs(renderer: &mut Renderer, pane: Rectangle, page: Size, pan: Pan, color: Color) {
    const THICKNESS: f32 = 4.0;
    const INSET: f32 = 4.0;
    let span = |room: f32, length: f32, fraction: f32| {
        let hidden = hidden_length(room, length);
        (hidden > 0.0).then(|| {
            let track = room - 4.0 * INSET;
            let size = (track * room / (room + hidden)).max(24.0).min(track);
            (
                2.0 * INSET + (track - size) * fraction.clamp(0.0, 1.0),
                size,
            )
        })
    };
    let mut thumb = |bounds: Rectangle| {
        renderer.fill_quad(
            Quad {
                bounds,
                border: Border {
                    radius: (THICKNESS / 2.0).into(),
                    ..Border::default()
                },
                ..Quad::default()
            },
            color,
        );
    };
    if let Some((start, size)) = span(pane.height, page.height, pan.y) {
        thumb(Rectangle {
            x: pane.x + pane.width - INSET - THICKNESS,
            y: pane.y + start,
            width: THICKNESS,
            height: size,
        });
    }
    if let Some((start, size)) = span(pane.width, page.width, pan.x) {
        thumb(Rectangle {
            x: pane.x + start,
            y: pane.y + pane.height - INSET - THICKNESS,
            width: size,
            height: THICKNESS,
        });
    }
}

fn draw_scene(
    renderer: &mut Renderer,
    scene: &PageScene,
    page: Rectangle,
    clip: Rectangle,
    frame: Color,
    mut draw_resource: impl FnMut(&mut Renderer, usize, Rectangle),
) {
    let scale = page.width / scene.width;
    let place = |area: &Area| Rectangle {
        x: page.x + area.x * scale,
        y: page.y + area.y * scale,
        width: area.width * scale,
        height: area.height * scale,
    };
    let Some(sheet) = page.intersection(&clip) else {
        return;
    };
    for item in &scene.items {
        match item {
            SceneItem::Highlight { area, color } => fill(renderer, place(area), paint(*color)),
            SceneItem::Image { area, resource } => {
                let area = place(area);
                if area.intersection(&sheet).is_some() {
                    draw_resource(renderer, *resource, area);
                }
            }
            SceneItem::Missing { area } => outline(renderer, place(area), frame, 1.0),
            SceneItem::Line(line) => draw_line(renderer, line, page, scale),
            SceneItem::Text(item) => {
                let size = item.size * scale;
                // A line box of 1.2 em puts the baseline 0.94 em below its top.
                let top = page.y + item.baseline * scale - 0.94 * size;
                let position = Point::new(page.x + item.x * scale, top);
                if top > sheet.y + sheet.height || top + 1.3 * size < sheet.y {
                    continue;
                }
                renderer.fill_text(
                    text::Text {
                        content: item.text.clone(),
                        bounds: Size::new(f32::INFINITY, 2.0 * size),
                        size: Pixels(size),
                        line_height: text::LineHeight::Relative(1.2),
                        font: installed_font(&item.font),
                        align_x: text::Alignment::Default,
                        align_y: alignment::Vertical::Top,
                        shaping: Shaping::Advanced,
                        wrapping: Wrapping::None,
                    },
                    position,
                    paint(item.color),
                    sheet,
                );
            }
        }
    }
}

fn paint(color: udfora_document::Color) -> Color {
    Color::from_rgba8(color.r, color.g, color.b, f32::from(color.a) / 255.0)
}

/// Lines are horizontal or vertical, so a rectangle is all it takes.
fn draw_line(renderer: &mut Renderer, line: &LineItem, page: Rectangle, scale: f32) {
    let thickness = (line.thickness * scale).max(1.0);
    let horizontal = (line.to.0 - line.from.0).abs() >= (line.to.1 - line.from.1).abs();
    let from = Point::new(
        page.x + line.from.0.min(line.to.0) * scale,
        page.y + line.from.1.min(line.to.1) * scale,
    );
    let length = if horizontal {
        (line.to.0 - line.from.0).abs() * scale
    } else {
        (line.to.1 - line.from.1).abs() * scale
    };
    let mut segment = |start: f32, length: f32| {
        let bounds = if horizontal {
            Rectangle {
                x: from.x + start,
                y: (from.y - thickness / 2.0).round(),
                width: length,
                height: thickness,
            }
        } else {
            Rectangle {
                x: (from.x - thickness / 2.0).round(),
                y: from.y + start,
                width: thickness,
                height: length,
            }
        };
        fill(renderer, bounds, paint(line.color));
    };
    let (dash, gap) = match line.style {
        BorderStyle::None => return,
        BorderStyle::Single | BorderStyle::Double | BorderStyle::Thick => {
            segment(0.0, length);
            return;
        }
        BorderStyle::Dashed => (4.0 * thickness, 3.0 * thickness),
        BorderStyle::Dotted => (thickness, 1.5 * thickness),
    };
    let stretch = (length / (dash + gap) / MAX_DASHES).max(1.0);
    let mut start = 0.0;
    while start < length {
        segment(start, (dash * stretch).min(length - start));
        start += (dash + gap) * stretch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(page: Size, pan: Pan) -> PageView<'static, PaneEvent> {
        let colors = PaneColors {
            backdrop: Color::BLACK,
            page_edge: Color::BLACK,
            thumb: Color::BLACK,
            focus: Color::BLACK,
            placeholder: Color::BLACK,
            difference: Color::BLACK,
        };
        PageView::new(page, None, pan, colors, |e| e)
    }

    fn scrolled(view: &PageView<'_, PaneEvent>, state: &mut State, dy: f32) -> Vec<PaneEvent> {
        let mut messages = Vec::new();
        view.scroll(
            state,
            Size::new(400.0, 300.0),
            Vector::new(0.0, dy),
            &mut Shell::new(&mut messages),
        );
        messages
    }

    #[test]
    fn a_fitting_page_is_centred_and_a_tall_one_starts_and_ends_at_its_margins() {
        let pane = Rectangle::new(Point::new(10.0, 20.0), Size::new(400.0, 300.0));
        let small = view(Size::new(200.0, 100.0), Pan { x: 0.7, y: 0.7 });
        assert_eq!(small.page_bounds(pane).position(), Point::new(110.0, 120.0));

        let tall = Size::new(368.0, 900.0);
        let top = view(tall, Pan::default()).page_bounds(pane);
        assert_eq!(top.y, pane.y + PAGE_MARGIN);
        let bottom = view(tall, Pan { x: 0.0, y: 1.0 }).page_bounds(pane);
        assert_eq!(bottom.y + bottom.height, pane.y + pane.height - PAGE_MARGIN);
    }

    #[test]
    fn the_wheel_scrolls_first_and_turns_the_page_only_beyond_the_edge() {
        let tall = Size::new(368.0, 900.0);
        let mut state = State::default();
        let moved = scrolled(&view(tall, Pan::default()), &mut state, 60.0);
        assert!(matches!(moved[..], [PaneEvent::Panned(Pan { y, .. })] if y > 0.0 && y < 1.0));

        let end = view(tall, Pan { x: 0.0, y: 1.0 });
        assert!(scrolled(&end, &mut state, 60.0).is_empty());
        assert_eq!(
            scrolled(&end, &mut state, 60.0),
            [PaneEvent::Turned { forward: true }]
        );
        // Changing direction starts over instead of turning at once.
        assert!(scrolled(&end, &mut state, 60.0).is_empty());
        let start = view(tall, Pan::default());
        assert!(scrolled(&start, &mut state, -60.0).is_empty());
        assert_eq!(
            scrolled(&start, &mut state, -60.0),
            [PaneEvent::Turned { forward: false }]
        );
    }

    #[test]
    fn dragging_and_scrolling_never_leave_the_page() {
        let tall = view(Size::new(900.0, 900.0), Pan { x: 0.5, y: 0.5 });
        let pane = Size::new(400.0, 300.0);
        assert_eq!(
            tall.moved(pane, Vector::new(1e9, -1e9)),
            Pan { x: 1.0, y: 0.0 }
        );
        let fitting = view(Size::new(100.0, 100.0), Pan::default());
        assert_eq!(fitting.moved(pane, Vector::new(50.0, 50.0)), Pan::default());
    }
}
