//! Pure tile grid geometry, thumbnail aspect fitting, RTL/LTR centering, 2D grid navigation, and tile pool sizing.

use crate::types::{Point, Size};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileSource {
    pub size: Option<Size>,
    pub is_icon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMetrics {
    pub thumbnail_limit: Size,
    pub min_tile_width: f64,
    pub fixed_content_width: Option<f64>,
    pub horizontal_insets: f64,
    pub tile_height: f64,
    pub width_max: f64,
    pub padding: f64,
    pub is_left_to_right: bool,
    pub search_visible: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridInput {
    pub widths: Vec<f64>,
    pub tile_height: f64,
    pub width_max: f64,
    pub padding: f64,
    pub is_left_to_right: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridResult {
    pub origins: Vec<Point>,
    pub rows: Vec<Vec<usize>>,
    pub max_x: f64,
    pub max_y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowPosition {
    pub column_from_left: usize,
    pub count: usize,
}

impl RowPosition {
    pub fn new(column: usize, count: usize, left_to_right: bool) -> Self {
        let column_from_left = if left_to_right {
            column
        } else {
            count.saturating_sub(1 + column)
        };
        Self {
            column_from_left,
            count,
        }
    }

    pub fn label_bounds(
        self,
        tile_width: f64,
        title_width: f64,
        viewport_width: f64,
        inset: f64,
        edge_padding: f64,
    ) -> (f64, f64) {
        let at_left = self.column_from_left == 0;
        let at_right = self.column_from_left + 1 == self.count;
        let edges = usize::from(at_left) + usize::from(at_right);
        let padding = (edges as f64) * edge_padding;
        let maximum = (tile_width * (self.count.min(2) as f64)).min(viewport_width) - inset * 2.0;
        let mut width = title_width.min(maximum).max(tile_width) - padding;
        if edges == 1 && title_width <= width - padding {
            width -= padding;
        }
        if at_left {
            return (edge_padding, width);
        }
        if at_right {
            return (tile_width - width - edge_padding, width);
        }
        (-((width - tile_width) / 2.0).max(0.0), width)
    }
}

impl GridResult {
    pub fn for_each_position<F>(&self, left_to_right: bool, mut apply: F)
    where
        F: FnMut(usize, usize, RowPosition),
    {
        for (row_index, row) in self.rows.iter().enumerate() {
            for (column, &index) in row.iter().enumerate() {
                apply(
                    index,
                    row_index,
                    RowPosition::new(column, row.len(), left_to_right),
                );
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPlan {
    pub sources: Vec<TileSource>,
    pub metrics: GridMetrics,
    pub thumbnail_sizes: Vec<Size>,
    pub widths: Vec<f64>,
    pub layout: GridResult,
    pub viewport_width: f64,
}

impl LayoutPlan {
    pub fn new(sources: Vec<TileSource>, metrics: GridMetrics) -> Self {
        let thumbnail_sizes: Vec<Size> = sources
            .iter()
            .map(|&s| TileGridLayout::thumbnail_size(s, metrics.thumbnail_limit))
            .collect();
        let widths: Vec<f64> = thumbnail_sizes
            .iter()
            .map(|sz| {
                let content_w = metrics.fixed_content_width.unwrap_or(sz.width);
                (content_w + metrics.horizontal_insets)
                    .round()
                    .max(metrics.min_tile_width)
                    .round()
            })
            .collect();

        let mut layout = TileGridLayout::compute(&GridInput {
            widths: widths.clone(),
            tile_height: metrics.tile_height,
            width_max: metrics.width_max,
            padding: metrics.padding,
            is_left_to_right: metrics.is_left_to_right,
        });

        let minimum = if metrics.search_visible || widths.is_empty() {
            metrics.width_max.min(320.0)
        } else {
            0.0
        };
        let viewport_width = layout.max_x.min(metrics.width_max).max(minimum);
        let crop = if metrics.is_left_to_right {
            0.0
        } else {
            TileGridLayout::right_to_left_crop_offset(metrics.width_max, viewport_width)
        };

        for row in &layout.rows {
            let offset = TileGridLayout::centering_offset(
                row.iter().map(|&idx| widths[idx]),
                metrics.padding,
                viewport_width,
            );
            let shift = if metrics.is_left_to_right {
                offset
            } else {
                -crop - offset
            };
            for &index in row {
                layout.origins[index].x += shift;
            }
        }

        Self {
            sources,
            metrics,
            thumbnail_sizes,
            widths,
            layout,
            viewport_width,
        }
    }

    pub fn matches(&self, sources: &[TileSource], metrics: &GridMetrics) -> bool {
        self.metrics == *metrics && self.sources.as_slice() == sources
    }
}

pub struct TileGridLayout;

impl TileGridLayout {
    pub fn thumbnail_size(source: TileSource, limit: Size) -> Size {
        let Some(size) = source.size else {
            return Size::ZERO;
        };
        if size.width <= 0.0 || size.height <= 0.0 {
            return Size::ZERO;
        }
        let image_width = size.width;
        let image_height = size.height;
        let thumbnail_width_max = limit.width;
        let thumbnail_height_max = limit.height;
        if !source.is_icon && image_width < thumbnail_width_max && image_height < thumbnail_height_max {
            return size;
        }
        let thumbnail_height = image_height.min(thumbnail_height_max);
        let thumbnail_width = image_width.min(thumbnail_width_max);
        let image_ratio = image_width / image_height;
        let thumbnail_ratio = thumbnail_width / thumbnail_height;
        let (width, height) = if thumbnail_ratio > image_ratio {
            (
                image_width * thumbnail_height / image_height,
                thumbnail_height,
            )
        } else if thumbnail_ratio < image_ratio {
            (
                thumbnail_width,
                image_height * thumbnail_width / image_width,
            )
        } else {
            (
                thumbnail_height_max / image_height * image_width,
                thumbnail_height_max,
            )
        };
        Size::new(width.round(), height.round())
    }

    pub fn compute(input: &GridInput) -> GridResult {
        let mut advance = input.padding;
        let mut y = input.padding;
        let mut max_x = 0.0f64;
        let mut origins = Vec::with_capacity(input.widths.len());
        let mut rows: Vec<Vec<usize>> = vec![Vec::new()];

        for (index, &width) in input.widths.iter().enumerate() {
            if !rows.last().expect("at least one row").is_empty()
                && (advance + width + input.padding).floor() > input.width_max
            {
                rows.push(Vec::new());
                advance = input.padding;
                y = (y + input.tile_height + input.padding).floor();
            }
            origins.push(Point::new(advance, y));
            rows.last_mut().expect("at least one row").push(index);
            advance = (advance + width + input.padding).floor();
            max_x = max_x.max(advance);
        }

        if !input.is_left_to_right {
            let right_edge = input.width_max.max(max_x);
            for (i, origin) in origins.iter_mut().enumerate() {
                origin.x = right_edge - origin.x - input.widths[i];
            }
        }

        GridResult {
            origins,
            rows,
            max_x,
            max_y: y + input.tile_height + input.padding,
        }
    }

    pub fn centering_offset<I>(widths: I, padding: f64, within: f64) -> f64
    where
        I: IntoIterator<Item = f64>,
    {
        let mut iter = widths.into_iter().peekable();
        if iter.peek().is_none() {
            return 0.0;
        }
        let row_width = iter.fold(padding, |acc, w| acc + w + padding);
        ((within - row_width) / 2.0).round().max(0.0)
    }

    pub fn right_to_left_crop_offset(layout_width: f64, viewport_width: f64) -> f64 {
        (layout_width - viewport_width).max(0.0)
    }

    pub fn first_size_that_fits<S: Copy, F>(
        candidates: &[S],
        height_max: f64,
        mut measure: F,
    ) -> Option<S>
    where
        F: FnMut(S) -> f64,
    {
        for (pos, &candidate) in candidates.iter().enumerate() {
            if measure(candidate) <= height_max || pos + 1 == candidates.len() {
                return Some(candidate);
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridCell {
    pub id: String,
    pub min_x: f64,
    pub max_x: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SwitcherGridNavigation {
    pub rows: Vec<Vec<GridCell>>,
    pub middle_x: f64,
    pub left_to_right: bool,
}

impl SwitcherGridNavigation {
    pub fn neighbour(&self, id: &str, row: usize, step: isize, allow_wrap: bool) -> Option<&str> {
        let current_row = self.rows.get(row)?;
        let origin = current_row.iter().find(|c| c.id == id)?;
        let row_count = self.rows.len() as isize;
        let next_signed = row as isize + step;
        if !allow_wrap && (next_signed < 0 || next_signed >= row_count) {
            return None;
        }
        let target_row_idx = next_signed.rem_euclid(row_count) as usize;
        let cells = &self.rows[target_row_idx];
        if cells.is_empty() {
            return None;
        }
        let x = (origin.min_x + origin.max_x) / 2.0;
        let left = x < self.middle_x;
        let leading = self.left_to_right == left;
        if leading {
            cells
                .iter()
                .find(|c| if left { c.max_x > x } else { c.min_x < x })
                .or_else(|| cells.last())
                .map(|c| c.id.as_str())
        } else {
            cells
                .iter()
                .rfind(|c| if left { c.max_x > x } else { c.min_x < x })
                .or_else(|| cells.first())
                .map(|c| c.id.as_str())
        }
    }
}

pub struct TilePool;

impl TilePool {
    pub fn tiles_to_add(pool_size: usize, window_count: usize, ui_is_built: bool) -> usize {
        if !ui_is_built {
            return 0;
        }
        window_count.saturating_sub(pool_size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_wraps_and_centers_rows() {
        let res = TileGridLayout::compute(&GridInput {
            widths: vec![100.0, 100.0, 100.0],
            tile_height: 80.0,
            width_max: 250.0,
            padding: 10.0,
            is_left_to_right: true,
        });
        assert_eq!(res.rows, vec![vec![0, 1], vec![2]]);
        assert_eq!(res.origins[0], Point::new(10.0, 10.0));
        assert_eq!(res.origins[1], Point::new(120.0, 10.0));
        assert_eq!(res.origins[2], Point::new(10.0, 100.0));
    }

    #[test]
    fn vertical_navigation_respects_wrap_and_center_alignment() {
        let nav = SwitcherGridNavigation {
            rows: vec![
                vec![
                    GridCell { id: "a".into(), min_x: 0.0, max_x: 100.0 },
                    GridCell { id: "b".into(), min_x: 110.0, max_x: 210.0 },
                ],
                vec![GridCell { id: "c".into(), min_x: 80.0, max_x: 180.0 }],
            ],
            middle_x: 105.0,
            left_to_right: true,
        };
        assert_eq!(nav.neighbour("b", 0, 1, false), Some("c"));
        assert_eq!(nav.neighbour("c", 1, 1, false), None);
        assert_eq!(nav.neighbour("c", 1, 1, true), Some("b"));
    }
}
