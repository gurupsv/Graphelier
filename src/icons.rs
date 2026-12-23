//! Vector icons drawn with the egui painter.
//!
//! These are stand-ins for the Figma SVG icon assets (which could not be downloaded in
//! this session). Each icon is described on a 16×16 grid and scaled to the requested size.

use egui::{vec2, Color32, Painter, Pos2, Shape, Stroke, StrokeKind};

use crate::theme::cr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    RelayMark,
    Breadcrumb,
    Cloud,
    Export,
    Import,
    Play,
    Graph,
    Braces,
    History,
    FrameworkGraph,
    Search,
    Stop,
    Conditional,
    Merge,
    Agent,
    Tool,
    Database,
    Connector,
    TopToBottom,
    LeftToRight,
    Cursor,
    Pan,
    Plus,
    Minus,
    Fit,
    SidebarRight,
    SidebarLeft,
    Check,
    Keyboard,
    Dots,
    DragHandle,
    Alert,
    Gear,
    Chart,
    Undo,
    Redo,
    File,
    Folder,
}

struct Ctx<'a> {
    p: &'a Painter,
    c: Pos2,
    s: f32,
    stroke: Stroke,
    color: Color32,
}

impl Ctx<'_> {
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.c + vec2((x - 8.0) / 16.0 * self.s, (y - 8.0) / 16.0 * self.s)
    }
    fn len(&self, v: f32) -> f32 {
        v / 16.0 * self.s
    }
    fn line(&self, a: (f32, f32), b: (f32, f32)) {
        self.p
            .line_segment([self.pt(a.0, a.1), self.pt(b.0, b.1)], self.stroke);
    }
    fn path(&self, pts: &[(f32, f32)], closed: bool) {
        let v: Vec<Pos2> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        if closed {
            self.p.add(Shape::closed_line(v, self.stroke));
        } else {
            self.p.add(Shape::line(v, self.stroke));
        }
    }
    fn circle(&self, c: (f32, f32), r: f32) {
        self.p
            .circle_stroke(self.pt(c.0, c.1), self.len(r), self.stroke);
    }
    fn dot(&self, c: (f32, f32), r: f32) {
        self.p
            .circle_filled(self.pt(c.0, c.1), self.len(r), self.color);
    }
    fn rect(&self, a: (f32, f32), b: (f32, f32), r: f32) {
        let rect = egui::Rect::from_two_pos(self.pt(a.0, a.1), self.pt(b.0, b.1));
        self.p
            .rect_stroke(rect, cr(self.len(r)), self.stroke, StrokeKind::Middle);
    }
    fn arc(&self, c: (f32, f32), rx: f32, ry: f32, a0: f32, a1: f32) -> Vec<(f32, f32)> {
        let n = 10;
        (0..=n)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                (c.0 + rx * a.cos(), c.1 + ry * a.sin())
            })
            .collect()
    }
}

pub fn paint(p: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32) {
    let w = (1.4 * size / 16.0).max(1.0);
    let g = Ctx {
        p,
        c: center,
        s: size,
        stroke: Stroke::new(w, color),
        color,
    };
    match icon {
        Icon::Play => g.path(&[(5.0, 3.5), (12.5, 8.0), (5.0, 12.5)], true),
        Icon::Stop => g.rect((3.5, 3.5), (12.5, 12.5), 2.0),
        Icon::Conditional => {
            g.line((8.0, 14.0), (8.0, 8.5));
            g.line((8.0, 8.5), (4.0, 5.0));
            g.line((8.0, 8.5), (12.0, 5.0));
            g.circle((4.0, 4.0), 1.5);
            g.circle((12.0, 4.0), 1.5);
        }
        Icon::Merge => {
            g.line((8.0, 2.0), (8.0, 7.5));
            g.line((8.0, 7.5), (4.0, 11.0));
            g.line((8.0, 7.5), (12.0, 11.0));
            g.circle((4.0, 12.0), 1.5);
            g.circle((12.0, 12.0), 1.5);
        }
        Icon::Agent => {
            g.rect((3.0, 5.5), (13.0, 13.0), 2.5);
            g.dot((6.0, 9.2), 0.9);
            g.dot((10.0, 9.2), 0.9);
            g.line((8.0, 5.5), (8.0, 3.2));
            g.dot((8.0, 2.6), 1.0);
        }
        Icon::Tool => {
            g.line((3.5, 12.5), (8.6, 7.4));
            g.p.circle_stroke(g.pt(10.6, 5.4), g.len(2.6), g.stroke);
        }
        Icon::Database => {
            g.path(&g.arc((8.0, 4.0), 4.6, 1.8, 0.0, 360.0), true);
            g.line((3.4, 4.0), (3.4, 12.0));
            g.line((12.6, 4.0), (12.6, 12.0));
            g.path(&g.arc((8.0, 8.0), 4.6, 1.8, 0.0, 180.0), false);
            g.path(&g.arc((8.0, 12.0), 4.6, 1.8, 0.0, 180.0), false);
        }
        Icon::Connector => {
            g.rect((2.0, 2.5), (5.5, 6.0), 1.0);
            g.rect((10.5, 10.0), (14.0, 13.5), 1.0);
            g.path(&[(5.5, 4.25), (8.0, 4.25), (8.0, 11.75), (10.5, 11.75)], false);
        }
        Icon::RelayMark => {
            // Used on the brand tile: white connected steps.
            g.rect((2.5, 2.5), (6.5, 6.5), 1.2);
            g.rect((9.5, 9.5), (13.5, 13.5), 1.2);
            g.path(&[(6.5, 4.5), (11.5, 4.5), (11.5, 9.5)], false);
            g.path(&[(4.5, 6.5), (4.5, 11.5), (9.5, 11.5)], false);
        }
        Icon::Graph => {
            g.rect((6.0, 2.0), (10.0, 5.5), 1.0);
            g.rect((2.0, 10.5), (6.0, 14.0), 1.0);
            g.rect((10.0, 10.5), (14.0, 14.0), 1.0);
            g.path(&[(8.0, 5.5), (8.0, 8.0), (4.0, 8.0), (4.0, 10.5)], false);
            g.path(&[(8.0, 8.0), (12.0, 8.0), (12.0, 10.5)], false);
        }
        Icon::FrameworkGraph => {
            g.circle((3.8, 8.0), 1.6);
            g.circle((12.2, 4.0), 1.6);
            g.circle((12.2, 12.0), 1.6);
            g.line((5.3, 7.4), (10.7, 4.6));
            g.line((5.3, 8.6), (10.7, 11.4));
        }
        Icon::Braces => {
            g.path(&[(6.5, 2.5), (5.0, 3.0), (5.0, 7.0), (3.5, 8.0), (5.0, 9.0), (5.0, 13.0), (6.5, 13.5)], false);
            g.path(&[(9.5, 2.5), (11.0, 3.0), (11.0, 7.0), (12.5, 8.0), (11.0, 9.0), (11.0, 13.0), (9.5, 13.5)], false);
        }
        Icon::History => {
            g.circle((8.0, 8.0), 5.6);
            g.path(&[(8.0, 4.8), (8.0, 8.0), (10.2, 9.4)], false);
        }
        Icon::Search => {
            g.circle((7.0, 7.0), 4.0);
            g.line((10.0, 10.0), (13.5, 13.5));
        }
        Icon::Import => {
            g.line((8.0, 2.5), (8.0, 9.5));
            g.path(&[(5.0, 6.8), (8.0, 9.8), (11.0, 6.8)], false);
            g.path(&[(3.0, 10.5), (3.0, 13.0), (13.0, 13.0), (13.0, 10.5)], false);
        }
        Icon::Export => {
            g.line((8.0, 2.5), (8.0, 9.5));
            g.path(&[(5.0, 5.2), (8.0, 2.2), (11.0, 5.2)], false);
            g.path(&[(3.0, 10.5), (3.0, 13.0), (13.0, 13.0), (13.0, 10.5)], false);
        }
        Icon::Cloud => {
            let mut pts = g.arc((4.6, 9.6), 2.4, 2.4, 90.0, 270.0);
            pts.extend(g.arc((8.0, 7.2), 3.4, 3.4, 190.0, 350.0));
            pts.extend(g.arc((11.4, 9.6), 2.4, 2.4, 270.0, 450.0));
            g.path(&pts, true);
            g.path(&[(6.4, 9.0), (7.6, 10.3), (9.8, 7.9)], false);
        }
        Icon::Breadcrumb => g.path(&[(5.5, 3.0), (10.5, 8.0), (5.5, 13.0)], false),
        Icon::TopToBottom => {
            g.line((8.0, 3.0), (8.0, 13.0));
            g.path(&[(4.5, 9.5), (8.0, 13.0), (11.5, 9.5)], false);
        }
        Icon::LeftToRight => {
            g.line((3.0, 8.0), (13.0, 8.0));
            g.path(&[(9.5, 4.5), (13.0, 8.0), (9.5, 11.5)], false);
        }
        Icon::Cursor => g.path(
            &[(4.0, 2.8), (4.0, 12.8), (6.6, 10.4), (8.6, 14.2), (10.4, 13.3), (8.5, 9.6), (12.0, 9.4)],
            true,
        ),
        Icon::Pan => {
            g.line((8.0, 2.0), (8.0, 14.0));
            g.line((2.0, 8.0), (14.0, 8.0));
            g.path(&[(6.2, 3.8), (8.0, 2.0), (9.8, 3.8)], false);
            g.path(&[(6.2, 12.2), (8.0, 14.0), (9.8, 12.2)], false);
            g.path(&[(3.8, 6.2), (2.0, 8.0), (3.8, 9.8)], false);
            g.path(&[(12.2, 6.2), (14.0, 8.0), (12.2, 9.8)], false);
        }
        Icon::Plus => {
            g.line((8.0, 3.0), (8.0, 13.0));
            g.line((3.0, 8.0), (13.0, 8.0));
        }
        Icon::Minus => g.line((3.0, 8.0), (13.0, 8.0)),
        Icon::Fit => {
            g.path(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)], false);
            g.path(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)], false);
            g.path(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)], false);
            g.path(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)], false);
        }
        Icon::SidebarLeft => {
            g.rect((2.5, 3.0), (13.5, 13.0), 2.0);
            g.line((6.0, 3.0), (6.0, 13.0));
        }
        Icon::SidebarRight => {
            g.rect((2.5, 3.0), (13.5, 13.0), 2.0);
            g.line((10.0, 3.0), (10.0, 13.0));
        }
        Icon::Check => g.path(&[(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)], false),
        Icon::Keyboard => {
            g.rect((1.5, 4.0), (14.5, 12.0), 2.0);
            for x in [4.5, 7.0, 9.5, 12.0] {
                g.dot((x, 7.0), 0.6);
            }
            g.line((5.0, 10.0), (11.0, 10.0));
        }
        Icon::Dots => {
            for x in [3.5, 8.0, 12.5] {
                g.dot((x, 8.0), 1.1);
            }
        }
        Icon::DragHandle => {
            for y in [4.0, 8.0, 12.0] {
                g.dot((6.0, y), 0.9);
                g.dot((10.0, y), 0.9);
            }
        }
        Icon::Undo => {
            g.path(&[(3.0, 6.5), (10.0, 6.5), (11.8, 7.0), (13.0, 8.2), (13.5, 10.0), (13.0, 11.8), (11.8, 13.0), (10.0, 13.5), (6.0, 13.5)], false);
            g.path(&[(5.8, 3.7), (3.0, 6.5), (5.8, 9.3)], false);
        }
        Icon::File => {
            g.path(&[(4.0, 2.0), (9.5, 2.0), (12.5, 5.0), (12.5, 14.0), (4.0, 14.0)], true);
            g.path(&[(9.5, 2.0), (9.5, 5.0), (12.5, 5.0)], false);
        }
        Icon::Folder => g.path(&[(2.0, 4.0), (6.2, 4.0), (7.8, 5.8), (14.0, 5.8), (14.0, 12.8), (2.0, 12.8)], true),
        Icon::Redo => {
            g.path(&[(13.0, 6.5), (6.0, 6.5), (4.2, 7.0), (3.0, 8.2), (2.5, 10.0), (3.0, 11.8), (4.2, 13.0), (6.0, 13.5), (10.0, 13.5)], false);
            g.path(&[(10.2, 3.7), (13.0, 6.5), (10.2, 9.3)], false);
        }
        Icon::Gear => {
            g.circle((8.0, 8.0), 2.2);
            g.circle((8.0, 8.0), 4.6);
            for k in 0..8 {
                let a = (k as f32 * 45.0).to_radians();
                g.line((8.0 + 4.6 * a.cos(), 8.0 + 4.6 * a.sin()), (8.0 + 6.6 * a.cos(), 8.0 + 6.6 * a.sin()));
            }
        }
        Icon::Chart => {
            g.rect((2.5, 8.5), (5.0, 13.5), 0.8);
            g.rect((6.8, 4.0), (9.3, 13.5), 0.8);
            g.rect((11.1, 6.5), (13.6, 13.5), 0.8);
        }
        Icon::Alert => {
            g.path(&[(8.0, 2.5), (14.0, 13.0), (2.0, 13.0)], true);
            g.line((8.0, 6.5), (8.0, 9.5));
            g.dot((8.0, 11.3), 0.7);
        }
    }
}
