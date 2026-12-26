//! Buttons, segments and radio rows that work with the keyboard. The buttons that come with Iced
//! can neither be reached with Tab nor pressed with Enter.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable};
use iced::advanced::widget::{Id, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, mouse, overlay};
use iced::keyboard::{self, key};
use iced::widget::operation::AbsoluteOffset;
use iced::widget::{Space, column, container, row, rule, text};
use iced::{
    Alignment, Border, Color, Element, Event, Length, Padding, Rectangle, Renderer, Size, Task,
    Theme, Vector, alignment, touch, window,
};

use crate::theme::{BODY, CONTROL_RADIUS, LEAD, Palette, SMALL, mix};

const RING_WIDTH: f32 = 2.0;
const RING_GAP: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The one action a view is about.
    Primary,
    Secondary,
    /// Text only until the pointer is over it.
    Quiet,
    Segment {
        selected: bool,
    },
    /// Fills the width of a list.
    Row,
}

pub struct Control<'a, Message> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    look: Look,
    palette: Palette,
    width: Length,
    height: Length,
    padding: Padding,
    align: Alignment,
}

pub fn control<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    look: Look,
    palette: Palette,
) -> Control<'a, Message> {
    let is_row = matches!(look, Look::Row);
    Control {
        content: content.into(),
        on_press: None,
        look,
        palette,
        width: if is_row { Length::Fill } else { Length::Shrink },
        height: match look {
            Look::Primary => Length::Fixed(40.0),
            Look::Row => Length::Shrink,
            _ => Length::Fixed(32.0),
        },
        padding: match look {
            Look::Primary => Padding::from([0, 20]),
            Look::Row => Padding::from([8, 12]),
            Look::Quiet => Padding::from([0, 8]),
            _ => Padding::from([0, 12]),
        },
        align: if is_row {
            Alignment::Start
        } else {
            Alignment::Center
        },
    }
}

impl<Message> Control<'_, Message> {
    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// `None` disables the control.
    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }

    fn colors(&self, hovered: bool, pressed: bool) -> Colors {
        let p = &self.palette;
        let enabled = self.on_press.is_some();
        let shade = |base: Color, ink: Color| {
            if pressed && enabled {
                mix(base, ink, 0.14)
            } else if hovered && enabled {
                mix(base, ink, 0.07)
            } else {
                base
            }
        };
        if !enabled && !matches!(self.look, Look::Segment { selected: true }) {
            return Colors {
                background: None,
                border: match self.look {
                    Look::Quiet | Look::Row => None,
                    _ => Some(p.hairline),
                },
                text: p.text_muted,
            };
        }
        match self.look {
            Look::Primary => Colors {
                background: Some(shade(p.accent, p.on_accent)),
                border: None,
                text: p.on_accent,
            },
            Look::Secondary => Colors {
                background: Some(shade(p.surface, p.text)),
                border: Some(p.outline),
                text: p.text,
            },
            Look::Quiet => Colors {
                background: (hovered || pressed).then(|| shade(p.surface, p.text)),
                border: None,
                text: if hovered || pressed {
                    p.text
                } else {
                    p.text_muted
                },
            },
            Look::Segment { selected: true } => Colors {
                background: Some(p.selection()),
                border: Some(p.accent),
                text: p.accent,
            },
            Look::Segment { selected: false } => Colors {
                background: Some(shade(p.surface, p.text)),
                border: Some(p.outline),
                text: p.text,
            },
            Look::Row => Colors {
                background: (hovered || pressed).then(|| shade(p.surface, p.text)),
                border: None,
                text: p.text,
            },
        }
    }
}

struct Colors {
    background: Option<Color>,
    border: Option<Color>,
    text: Color,
}

#[derive(Debug, Default)]
struct State {
    pressed: bool,
    hovered: bool,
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

impl<Message: Clone> Widget<Message, Theme, Renderer> for Control<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let align = self.align;
        layout::positioned(
            limits,
            self.width,
            self.height,
            self.padding,
            |limits| {
                self.content.as_widget_mut().layout(
                    &mut tree.children[0],
                    renderer,
                    &limits.loose(),
                )
            },
            |content, size| content.align(align, Alignment::Center, size),
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        // A control that was just disabled keeps its place in the order until focus moves on.
        if self.on_press.is_some() || state.focused {
            operation.focusable(None, layout.bounds(), state);
        }
        operation.traverse(&mut |operation| {
            if let Some(content) = layout.children().next() {
                self.content.as_widget_mut().operate(
                    &mut tree.children[0],
                    content,
                    renderer,
                    operation,
                );
            }
        });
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
        let over = cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                let enabled = self.on_press.is_some();
                if state.focused || over {
                    shell.request_redraw();
                }
                state.focus_visible = false;
                state.focused = over && enabled;
                state.pressed = over && enabled;
                if state.pressed {
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if std::mem::take(&mut state.pressed) {
                    if over && let Some(message) = &self.on_press {
                        shell.publish(message.clone());
                    }
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => state.pressed = false,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Enter | key::Named::Space),
                modifiers,
                repeat,
                ..
            }) if state.focused && modifiers.is_empty() => {
                if !repeat && let Some(message) = &self.on_press {
                    shell.publish(message.clone());
                }
                shell.capture_event();
            }
            Event::Window(window::Event::RedrawRequested(_)) => state.hovered = over,
            _ if state.hovered != over => shell.request_redraw(),
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        match (cursor.is_over(layout.bounds()), &self.on_press) {
            (true, Some(_)) => mouse::Interaction::Pointer,
            (true, None) => mouse::Interaction::NotAllowed,
            (false, _) => mouse::Interaction::None,
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let colors = self.colors(state.hovered, state.pressed);
        if colors.background.is_some() || colors.border.is_some() {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        color: colors.border.unwrap_or(Color::TRANSPARENT),
                        width: if colors.border.is_some() { 1.0 } else { 0.0 },
                        radius: CONTROL_RADIUS.into(),
                    },
                    ..Quad::default()
                },
                colors.background.unwrap_or(Color::TRANSPARENT),
            );
        }
        if let Some(content) = layout.children().next() {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                &renderer::Style {
                    text_color: colors.text,
                },
                content,
                cursor,
                viewport,
            );
        }
        if state.focus_visible {
            // Rows touch the edges of their list, so their ring goes inside.
            let ring = if matches!(self.look, Look::Row) {
                bounds
            } else {
                bounds.expand(RING_GAP + RING_WIDTH)
            };
            renderer.with_layer(*viewport, |renderer| {
                renderer.fill_quad(
                    Quad {
                        bounds: ring,
                        border: Border {
                            color: self.palette.accent,
                            width: RING_WIDTH,
                            radius: (CONTROL_RADIUS + RING_GAP).into(),
                        },
                        ..Quad::default()
                    },
                    Color::TRANSPARENT,
                );
            });
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next()?,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<Control<'a, Message>> for Element<'a, Message> {
    fn from(control: Control<'a, Message>) -> Self {
        Element::new(control)
    }
}

pub fn label<'a, Message: Clone + 'a>(
    content: impl text::IntoFragment<'a>,
    look: Look,
    palette: Palette,
) -> Control<'a, Message> {
    let size = if look == Look::Primary { LEAD } else { BODY };
    control(
        text(content).size(size).wrapping(text::Wrapping::None),
        look,
        palette,
    )
}

/// A row of options of which one is selected.
pub fn segments<'a, Value: Copy + PartialEq, Message: Clone + 'a>(
    options: impl IntoIterator<Item = (Value, &'a str)>,
    selected: Value,
    palette: Palette,
    on_select: impl Fn(Value) -> Message,
) -> Element<'a, Message> {
    row(options.into_iter().map(|(value, name)| {
        let look = Look::Segment {
            selected: value == selected,
        };
        label(name, look, palette).on_press(on_select(value)).into()
    }))
    .spacing(4)
    .into()
}

pub fn radio_row<'a, Message: Clone + 'a>(
    title: &'a str,
    description: Option<&'a str>,
    selected: bool,
    palette: Palette,
    message: Message,
) -> Element<'a, Message> {
    let dot = container(Space::new().width(6).height(6)).style(move |_: &Theme| container::Style {
        background: selected.then_some(palette.accent.into()),
        border: Border {
            radius: 3.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    });
    let marker = container(dot)
        .center(16)
        .style(move |_: &Theme| container::Style {
            border: Border {
                color: if selected {
                    palette.accent
                } else {
                    palette.outline
                },
                width: if selected { 2.0 } else { 1.0 },
                radius: 8.0.into(),
            },
            ..container::Style::default()
        });
    control(
        row![
            container(marker).padding(Padding::default().top(1)),
            column![text(title).size(BODY)]
                .push(description.map(|s| text(s).size(SMALL).color(palette.text_muted)))
                .spacing(2)
        ]
        .spacing(10),
        Look::Row,
        palette,
    )
    .on_press(message)
    .into()
}

/// The heading of a list: its name on the left, its count on the right, a hairline underneath.
/// Printed ledgers are ruled the same way.
pub fn ledger_heading<'a, Message: 'a>(
    title: impl text::IntoFragment<'a>,
    count: impl text::IntoFragment<'a>,
    palette: Palette,
) -> Element<'a, Message> {
    column![
        row![
            text(title).size(SMALL).color(palette.text_muted),
            Space::new().width(Length::Fill),
            text(count).size(SMALL).color(palette.text_muted),
        ]
        .spacing(8),
        hairline(palette),
    ]
    .spacing(6)
    .into()
}

pub fn hairline<'a, Message: 'a>(palette: Palette) -> Element<'a, Message> {
    rule::horizontal(1)
        .style(move |_: &Theme| rule::Style {
            color: palette.hairline,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

pub fn vertical_hairline<'a, Message: 'a>(palette: Palette) -> Element<'a, Message> {
    rule::vertical(1)
        .style(move |_: &Theme| rule::Style {
            color: palette.hairline,
            radius: 0.0.into(),
            fill_mode: rule::FillMode::Full,
            snap: true,
        })
        .into()
}

/// Moves the keyboard focus and scrolls the control that received it into view.
pub fn move_focus<Message: Send + 'static>(backwards: bool) -> Task<Message> {
    let step = if backwards {
        iced::widget::operation::focus_previous()
    } else {
        iced::widget::operation::focus_next()
    };
    step.chain(
        iced::advanced::widget::operate(RevealFocused::default())
            .then(|(id, offset)| iced::widget::operation::scroll_by(id, offset)),
    )
}

#[derive(Clone)]
struct ScrollArea {
    id: Id,
    bounds: Rectangle,
    translation: Vector,
}

/// Finds out how far the scroll area around the focused control has to move.
#[derive(Default)]
struct RevealFocused {
    entered: Option<ScrollArea>,
    around: Vec<ScrollArea>,
    found: Option<(Id, AbsoluteOffset)>,
}

fn reveal_distance(control: Rectangle, area: &ScrollArea) -> f32 {
    const MARGIN: f32 = 12.0;
    let top = area.bounds.y + area.translation.y;
    let bottom = top + area.bounds.height;
    if control.y - MARGIN < top {
        control.y - MARGIN - top
    } else if control.y + control.height + MARGIN > bottom {
        control.y + control.height + MARGIN - bottom
    } else {
        0.0
    }
}

impl Operation<(Id, AbsoluteOffset)> for RevealFocused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<(Id, AbsoluteOffset)>)) {
        let entered = self.entered.take();
        let depth = self.around.len();
        self.around.extend(entered);
        operate(self);
        self.around.truncate(depth);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.entered = id.map(|id| ScrollArea {
            id: id.clone(),
            bounds,
            translation,
        });
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused()
            && let Some(area) = self.around.last()
        {
            let y = reveal_distance(bounds, area);
            if y != 0.0 {
                self.found = Some((area.id.clone(), AbsoluteOffset { x: 0.0, y }));
            }
        }
    }

    fn finish(&self) -> Outcome<(Id, AbsoluteOffset)> {
        self.found.clone().map_or(Outcome::None, Outcome::Some)
    }
}

/// Text that stays on one line and is cut at the edge, for names of unknown length.
pub fn single_line<'a, Message: 'a>(
    content: impl text::IntoFragment<'a>,
    size: f32,
    color: Color,
) -> Element<'a, Message> {
    container(
        text(content)
            .size(size)
            .color(color)
            .wrapping(text::Wrapping::None)
            .align_y(alignment::Vertical::Center),
    )
    .clip(true)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::LIGHT;
    use iced::Point;

    fn state_after(events: &[Event], over: bool, enabled: bool) -> (State, Vec<u8>) {
        let mut control: Control<'_, u8> =
            label("Dönüştür", Look::Primary, LIGHT).on_press_maybe(enabled.then_some(7));
        let mut tree = Tree::new(&control as &dyn Widget<u8, Theme, Renderer>);
        tree.state.downcast_mut::<State>().focus();
        let node = layout::Node::new(Size::new(100.0, 40.0));
        let position = Point::new(if over { 10.0 } else { 500.0 }, 10.0);
        let mut published = Vec::new();
        let renderer = <Renderer as iced::advanced::renderer::Headless>::new(
            iced::Font::DEFAULT,
            iced::Pixels(13.0),
            Some("tiny-skia"),
        );
        let renderer = iced::futures::executor::block_on(renderer).expect("software renderer");
        for event in events {
            control.update(
                &mut tree,
                event,
                Layout::new(&node),
                mouse::Cursor::Available(position),
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut Shell::new(&mut published),
                &Rectangle::with_size(Size::new(800.0, 600.0)),
            );
        }
        let state = std::mem::take(tree.state.downcast_mut::<State>());
        (state, published)
    }

    fn key(named: key::Named, repeat: bool) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(named),
            modified_key: keyboard::Key::Named(named),
            physical_key: key::Physical::Code(key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat,
        })
    }

    const DOWN: Event = Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    const UP: Event = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));

    #[test]
    fn keyboard_and_mouse_press_a_control_once() {
        let enter = [key(key::Named::Enter, false), key(key::Named::Enter, true)];
        assert_eq!(state_after(&enter, false, true).1, [7]);
        assert_eq!(
            state_after(&[key(key::Named::Space, false)], false, true).1,
            [7]
        );
        assert_eq!(state_after(&[DOWN, UP], true, true).1, [7]);
        assert!(state_after(&[DOWN, UP], false, true).1.is_empty());
    }

    #[test]
    fn a_disabled_control_does_nothing_and_a_click_elsewhere_takes_the_focus_away() {
        assert!(state_after(&[DOWN, UP], true, false).1.is_empty());
        assert!(
            state_after(&[key(key::Named::Enter, false)], true, false)
                .1
                .is_empty()
        );
        let (state, _) = state_after(&[DOWN], false, true);
        assert!(!state.focused && !state.focus_visible);
        let (state, _) = state_after(&[DOWN], true, true);
        assert!(state.focused && !state.focus_visible);
    }

    #[test]
    fn a_control_outside_its_scroll_area_is_brought_into_view() {
        let area = |scrolled: f32| ScrollArea {
            id: Id::new("list"),
            bounds: Rectangle::new(Point::new(0.0, 100.0), Size::new(300.0, 200.0)),
            translation: Vector::new(0.0, scrolled),
        };
        let at = |y: f32| Rectangle::new(Point::new(0.0, y), Size::new(300.0, 40.0));
        assert_eq!(reveal_distance(at(180.0), &area(0.0)), 0.0);
        assert_eq!(reveal_distance(at(400.0), &area(0.0)), 152.0);
        assert_eq!(reveal_distance(at(100.0), &area(80.0)), -92.0);
    }
}
