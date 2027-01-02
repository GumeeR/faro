//! La tabla de propiedades largas: de aquí sale todo lo demás.
//!
//! Cada fila dice cómo se llama la propiedad, con qué tipo se escribe y con cuál se calcula, cuánto vale al principio y qué
//! hay que rehacer cuando cambia. Los grupos deciden qué se hereda y qué se comparte: un estilo guarda un puntero por grupo,
//! así que dos elementos que solo se diferencian en el margen comparten todo menos los espacios.

/// Pasa la tabla entera a otra macro. Las filas son
/// `Variante campo "nombre": TipoEscrito => TipoCalculado = inicial, Cambio, marcas…;`
/// y el tipo calculado se omite cuando es el mismo.
///
/// Marcas: `quirky`, admite números sin unidad y colores sin `#` en modo de compatibilidad; `own`, su método de lectura se
/// escribe a mano porque no basta con mirar el campo.
///
/// Lo que se ponga entre llaves detrás del nombre de la macro le llega tal cual delante de la tabla.
macro_rules! with_longhands {
    ($callback:ident $({ $($extra:tt)* })?) => {
        $callback! {
            $({ $($extra)* })?
            inherited FontGroup font {
                FontFamily font_family "font-family": FontFamilies = FontFamilies::initial(), Layout;
                FontSize font_size "font-size": SpecifiedFontSize => FontSize = FontSize::MEDIUM, Layout, quirky;
                FontWeight font_weight "font-weight": SpecifiedFontWeight => f32 = 400.0, Layout;
                FontStretch font_stretch "font-stretch": SpecifiedFontStretch => Percent100 = Percent100(100.0), Layout;
                FontStyle font_style "font-style": SpecifiedFontStyle => FontStyle = FontStyle::Normal, Layout;
                FontVariantLigatures font_variant_ligatures "font-variant-ligatures":
                    SpecifiedLigatures => NoneOrLigatures = NoneOrLigatures::NORMAL, Layout;
                FontVariantCaps font_variant_caps "font-variant-caps": FontVariantCaps = FontVariantCaps::Normal, Layout;
                FontVariantNumeric font_variant_numeric "font-variant-numeric":
                    SpecifiedFlags<FontVariantNumeric> => FontVariantNumeric = FontVariantNumeric::NORMAL, Layout;
                FontVariantEastAsian font_variant_east_asian "font-variant-east-asian":
                    SpecifiedFlags<FontVariantEastAsian> => FontVariantEastAsian = FontVariantEastAsian::NORMAL, Layout;
                FontVariantAlternates font_variant_alternates "font-variant-alternates":
                    FontVariantAlternates = FontVariantAlternates::normal(), Layout;
                FontVariantPosition font_variant_position "font-variant-position":
                    FontVariantPosition = FontVariantPosition::Normal, Layout;
                FontVariantEmoji font_variant_emoji "font-variant-emoji":
                    FontVariantEmoji = FontVariantEmoji::Normal, Layout;
                FontKerning font_kerning "font-kerning": FontKerning = FontKerning::Auto, Layout;
                FontOpticalSizing font_optical_sizing "font-optical-sizing": AutoNone = AutoNone::Auto, Layout;
                FontFeatureSettings font_feature_settings "font-feature-settings":
                    SpecifiedFeatures => NormalOr<TagSettings<i32>> = NormalOr::Normal, Layout;
                FontVariationSettings font_variation_settings "font-variation-settings":
                    SpecifiedVariations => NormalOr<TagSettings<f32>> = NormalOr::Normal, Layout;
                FontSizeAdjust font_size_adjust "font-size-adjust":
                    NoneOr<SpecifiedSizeAdjust> => NoneOr<FontSizeAdjust> = NoneOr::None, Layout;
                FontLanguageOverride font_language_override "font-language-override":
                    NormalOr<LanguageTag> = NormalOr::Normal, Layout;
                FontPalette font_palette "font-palette": FontPalette = FontPalette::Normal, Paint;
                FontSynthesisWeight font_synthesis_weight "font-synthesis-weight": AutoNone = AutoNone::Auto, Layout;
                FontSynthesisStyle font_synthesis_style "font-synthesis-style": AutoNone = AutoNone::Auto, Layout;
                FontSynthesisSmallCaps font_synthesis_small_caps "font-synthesis-small-caps":
                    AutoNone = AutoNone::Auto, Layout;
                TextRendering text_rendering "text-rendering": TextRendering = TextRendering::Auto, Layout;
                WebkitFontSmoothing font_smoothing "-webkit-font-smoothing": FontSmoothing = FontSmoothing::Auto, Paint;
                TextSizeAdjust text_size_adjust "text-size-adjust":
                    SpecifiedTextSizeAdjust => TextSizeAdjust = TextSizeAdjust::Auto, Layout;
                WebkitLocale locale "-webkit-locale": AutoOr<Locale> = AutoOr::Auto, Layout;
                LineHeight line_height "line-height": SpecifiedLineHeight => LineHeight = LineHeight::Normal, Layout;
            }

            inherited TextGroup text {
                Direction direction "direction": Direction = Direction::Ltr, Layout;
                WritingMode writing_mode "writing-mode": Legacy<WritingMode> => WritingMode = WritingMode::HorizontalTb, Rebuild;
                TextOrientation text_orientation "text-orientation":
                    Legacy<TextOrientation> => TextOrientation = TextOrientation::Mixed, Layout;
                TextCombineUpright text_combine_upright "text-combine-upright":
                    TextCombineUpright = TextCombineUpright::None, Layout;
                TextAlign text_align "text-align": SpecifiedTextAlign => TextAlign = TextAlign::Start, Layout;
                TextAlignLast text_align_last "text-align-last": TextAlignLast = TextAlignLast::Auto, Layout;
                TextJustify text_justify "text-justify": TextJustify = TextJustify::Auto, Layout;
                TextIndent text_indent "text-indent":
                    TextIndent<Specified> => TextIndent = TextIndent::NONE, Layout, quirky;
                TextTransform text_transform "text-transform": TextTransform = TextTransform::None, Layout;
                WhiteSpaceCollapse white_space_collapse "white-space-collapse":
                    WhiteSpaceCollapse = WhiteSpaceCollapse::Collapse, Rebuild;
                TextWrapMode text_wrap_mode "text-wrap-mode": TextWrapMode = TextWrapMode::Wrap, Layout;
                TextWrapStyle text_wrap_style "text-wrap-style": TextWrapStyle = TextWrapStyle::Auto, Layout;
                WordBreak word_break "word-break": WordBreak = WordBreak::Normal, Layout;
                OverflowWrap overflow_wrap "overflow-wrap": OverflowWrap = OverflowWrap::Normal, Layout;
                LineBreak line_break "line-break": LineBreak = LineBreak::Auto, Layout;
                WebkitLineBreak webkit_line_break "-webkit-line-break": WebkitLineBreak = WebkitLineBreak::Auto, Layout;
                Hyphens hyphens "hyphens": Hyphens = Hyphens::Manual, Layout;
                HyphenateCharacter hyphenate_character "hyphenate-character": AutoOr<CssString> = AutoOr::Auto, Layout;
                HyphenateLimitChars hyphenate_limit_chars "hyphenate-limit-chars":
                    HyphenateLimitChars<Specified> => HyphenateLimitChars = HyphenateLimitChars::AUTO, Layout;
                TabSize tab_size "tab-size": NonNegative<TabSize<Specified>> => TabSize = TabSize::Number(8.0), Layout;
                LetterSpacing letter_spacing "letter-spacing":
                    SpecifiedSpacing => LetterSpacing = LetterSpacing(LengthOrPercentage::ZERO), Layout, quirky;
                WordSpacing word_spacing "word-spacing":
                    SpecifiedWordSpacing => LengthOrPercentage = LengthOrPercentage::ZERO, Layout, quirky;
                TextSpacingTrim text_spacing_trim "text-spacing-trim": TextSpacingTrim = TextSpacingTrim::Normal, Layout;
                TextAutospace text_autospace "text-autospace": TextAutospace = TextAutospace::NoAutospace, Layout;
                TextDecorationSkipInk text_decoration_skip_ink "text-decoration-skip-ink":
                    TextDecorationSkipInk = TextDecorationSkipInk::Auto, Paint;
                TextUnderlineOffset text_underline_offset "text-underline-offset":
                    AutoOr<LengthPercentage> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Paint;
                TextUnderlinePosition text_underline_position "text-underline-position":
                    TextUnderlinePosition = TextUnderlinePosition::AUTO, Paint;
                TextEmphasisStyle text_emphasis_style "text-emphasis-style":
                    NoneOr<SpecifiedEmphasisStyle> => NoneOr<TextEmphasisStyle> = NoneOr::None, Layout;
                TextEmphasisPosition text_emphasis_position "text-emphasis-position":
                    SpecifiedEmphasisPosition => TextEmphasisPosition = TextEmphasisPosition::OVER, Layout;
                TextShadow text_shadow "text-shadow": SpecifiedTextShadows => TextShadows = TextShadows::none(), Paint;
                TextBoxEdge text_box_edge "text-box-edge": AutoOr<TextBoxEdge> = AutoOr::Auto, Layout;
                RubyPosition ruby_position "ruby-position": RubyPosition = RubyPosition::Over, Layout;
                RubyAlign ruby_align "ruby-align": RubyAlign = RubyAlign::SpaceAround, Layout;
                WebkitTextSecurity text_security "-webkit-text-security": TextSecurity = TextSecurity::None, Layout;
                WebkitRtlOrdering rtl_ordering "-webkit-rtl-ordering": RtlOrdering = RtlOrdering::Logical, Layout;
                Orphans orphans "orphans": Amount<{ i16::MAX as i32 }> => i32 = 2, Layout;
                Widows widows "widows": Amount<{ i16::MAX as i32 }> => i32 = 2, Layout;
            }

            inherited InkGroup ink {
                Color color "color": TextColor => AbsoluteColor = AbsoluteColor::BLACK, Paint, quirky;
                ColorScheme color_scheme "color-scheme": ColorScheme = ColorScheme::normal(), Paint;
                WebkitTextFillColor text_fill_color "-webkit-text-fill-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint;
                WebkitTextStrokeColor text_stroke_color "-webkit-text-stroke-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint;
                WebkitTextStrokeWidth text_stroke_width "-webkit-text-stroke-width": TextStrokeWidth => Px = Px(0.0), Paint;
                TextEmphasisColor text_emphasis_color "text-emphasis-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint;
                CaretColor caret_color "caret-color": AutoOr<SpecifiedColor> => AutoOr<Color> = AutoOr::Auto, Paint;
                CaretShape caret_shape "caret-shape": CaretShape = CaretShape::Auto, Paint;
                CaretAnimation caret_animation "caret-animation": CaretAnimation = CaretAnimation::Auto, Paint;
                AccentColor accent_color "accent-color": AutoOr<SpecifiedColor> => AutoOr<Color> = AutoOr::Auto, Paint;
                WebkitTapHighlightColor tap_highlight_color "-webkit-tap-highlight-color":
                    SpecifiedColor => Color = Color::Absolute(AbsoluteColor::rgba(0.0, 0.0, 0.0, 0.18)), None;
                ScrollbarColor scrollbar_color "scrollbar-color":
                    AutoOr<ScrollbarColors<Specified>> => AutoOr<ScrollbarColors> = AutoOr::Auto, Paint;
                ForcedColorAdjust forced_color_adjust "forced-color-adjust":
                    ForcedColorAdjust = ForcedColorAdjust::Auto, Paint;
                PrintColorAdjust print_color_adjust "print-color-adjust":
                    PrintColorAdjust = PrintColorAdjust::Economy, Paint;
            }

            inherited InheritedGroup inherited {
                Visibility visibility "visibility": Visibility = Visibility::Visible, Paint;
                Cursor cursor "cursor": SpecifiedCursor => Cursor = Cursor::auto(), None;
                PointerEvents pointer_events "pointer-events": PointerEvents = PointerEvents::Auto, None;
                UserSelect user_select "user-select": UserSelect = UserSelect::Auto, None;
                WebkitUserModify user_modify "-webkit-user-modify": UserModify = UserModify::ReadOnly, Layout;
                Interactivity interactivity "interactivity": Interactivity = Interactivity::Auto, None;
                InterpolateSize interpolate_size "interpolate-size": InterpolateSize = InterpolateSize::NumericOnly, None;
                ListStyleType list_style_type "list-style-type": ListStyleType = ListStyleType::disc(), Rebuild;
                ListStylePosition list_style_position "list-style-position":
                    ListStylePosition = ListStylePosition::Outside, Rebuild;
                ListStyleImage list_style_image "list-style-image":
                    NoneOr<Image<Specified>> => NoneOr<Image> = NoneOr::None, Rebuild;
                Quotes quotes "quotes": Quotes = Quotes::Auto, Rebuild;
                BorderCollapse border_collapse "border-collapse": BorderCollapse = BorderCollapse::Separate, Rebuild;
                BorderSpacing border_spacing "border-spacing":
                    Pair<CellGap> => Pair<Px> = Pair::both(Px(0.0)), Layout, quirky;
                CaptionSide caption_side "caption-side": CaptionSide = CaptionSide::Top, Layout;
                EmptyCells empty_cells "empty-cells": EmptyCells = EmptyCells::Show, Paint;
                ImageRendering image_rendering "image-rendering": ImageRendering = ImageRendering::Auto, Paint;
                ImageOrientation image_orientation "image-orientation":
                    ImageOrientation = ImageOrientation::FromImage, Layout;
                Speak speak "speak": Speak = Speak::Normal, None;
            }

            inherited SvgGroup svg {
                Fill fill "fill": Paint<Specified> => Paint = Paint::Color(Color::BLACK), Paint;
                FillOpacity fill_opacity "fill-opacity": Alpha => f32 = 1.0, Paint;
                FillRule fill_rule "fill-rule": FillRuleKeyword = FillRuleKeyword::Nonzero, Paint;
                Stroke stroke "stroke": Paint<Specified> => Paint = Paint::None, Paint;
                StrokeOpacity stroke_opacity "stroke-opacity": Alpha => f32 = 1.0, Paint;
                StrokeWidth stroke_width "stroke-width":
                    NonNegative<SvgLength> => LengthOrPercentage = LengthOrPercentage::Length(1.0), Paint;
                StrokeDasharray stroke_dasharray "stroke-dasharray":
                    SpecifiedDashArray => DashArray = DashArray::none(), Paint;
                StrokeDashoffset stroke_dashoffset "stroke-dashoffset":
                    SvgLength => LengthOrPercentage = LengthOrPercentage::ZERO, Paint;
                StrokeLinecap stroke_linecap "stroke-linecap": LineCap = LineCap::Butt, Paint;
                StrokeLinejoin stroke_linejoin "stroke-linejoin": LineJoin = LineJoin::Miter, Paint;
                StrokeMiterlimit stroke_miterlimit "stroke-miterlimit": NonNegative<Number> => f32 = 4.0, Paint;
                PaintOrder paint_order "paint-order": NormalOr<PaintOrder> = NormalOr::Normal, Paint;
                ClipRule clip_rule "clip-rule": FillRuleKeyword = FillRuleKeyword::Nonzero, Paint;
                MarkerStart marker_start "marker-start": NoneOr<SpecifiedUrl> => NoneOr<Url> = NoneOr::None, Paint;
                MarkerMid marker_mid "marker-mid": NoneOr<SpecifiedUrl> => NoneOr<Url> = NoneOr::None, Paint;
                MarkerEnd marker_end "marker-end": NoneOr<SpecifiedUrl> => NoneOr<Url> = NoneOr::None, Paint;
                TextAnchor text_anchor "text-anchor": TextAnchor = TextAnchor::Start, Layout;
                DominantBaseline dominant_baseline "dominant-baseline": DominantBaseline = DominantBaseline::Auto, Layout;
                ColorInterpolation color_interpolation "color-interpolation":
                    ColorInterpolation = ColorInterpolation::Srgb, Paint;
                ColorInterpolationFilters color_interpolation_filters "color-interpolation-filters":
                    ColorInterpolation = ColorInterpolation::LinearRgb, Paint;
                ColorRendering color_rendering "color-rendering": ColorRendering = ColorRendering::Auto, Paint;
                ShapeRendering shape_rendering "shape-rendering": ShapeRendering = ShapeRendering::Auto, Paint;
            }

            reset BoxGroup boxes {
                Display computed_display "display": SpecifiedDisplay => Display = Display::INLINE, Rebuild;
                Position position "position": PositionScheme = PositionScheme::Static, Rebuild;
                Float float "float": Float = Float::None, Rebuild;
                Clear clear "clear": Clear = Clear::None, Layout;
                OverflowX overflow_x "overflow-x": Legacy<Overflow> => Overflow = Overflow::Visible, Layout;
                OverflowY overflow_y "overflow-y": Legacy<Overflow> => Overflow = Overflow::Visible, Layout;
                OverflowClipMargin overflow_clip_margin "overflow-clip-margin":
                    SpecifiedClipMargin => ClipMargin = ClipMargin::NONE, Paint;
                ZIndex z_index "z-index": AutoOr<Integer> => AutoOr<i32> = AutoOr::Auto, Paint;
                BoxSizing box_sizing "box-sizing": BoxSizing = BoxSizing::ContentBox, Layout;
                VerticalAlign vertical_align "vertical-align":
                    VerticalAlign<Specified> => VerticalAlign = VerticalAlign::Keyword(VerticalAlignKeyword::Baseline), Layout,
                    quirky;
                BaselineSource baseline_source "baseline-source": BaselineSource = BaselineSource::Auto, Layout;
                AlignmentBaseline alignment_baseline "alignment-baseline":
                    AlignmentBaseline = AlignmentBaseline::Auto, Layout;
                BaselineShift baseline_shift "baseline-shift":
                    SpecifiedBaselineShift => BaselineShift = BaselineShift::Length(LengthOrPercentage::ZERO), Layout;
                UnicodeBidi unicode_bidi "unicode-bidi": Legacy<UnicodeBidi> => UnicodeBidi = UnicodeBidi::Normal, Layout;
                TableLayout table_layout "table-layout": TableLayout = TableLayout::Auto, Layout;
                BreakBefore break_before "break-before": BreakBetween = BreakBetween::Auto, Layout;
                BreakAfter break_after "break-after": BreakBetween = BreakBetween::Auto, Layout;
                BreakInside break_inside "break-inside": BreakInside = BreakInside::Auto, Layout;
                BoxDecorationBreak box_decoration_break "box-decoration-break":
                    BoxDecorationBreak = BoxDecorationBreak::Slice, Layout;
                Contain contain "contain": SpecifiedContain => Contain = Contain::NONE, Rebuild;
                ContainerType container_type "container-type": ContainerType = ContainerType::NORMAL, Rebuild;
                ContainerName container_name "container-name": ContainerNames = ContainerNames::none(), None;
                ContentVisibility content_visibility "content-visibility":
                    ContentVisibility = ContentVisibility::Visible, Rebuild;
                Isolation isolation "isolation": Isolation = Isolation::Auto, Paint;
                Zoom zoom "zoom": SpecifiedZoom => f32 = 1.0, Layout;
                TextOverflow text_overflow "text-overflow": TextOverflow = TextOverflow::Clip, Layout;
                TextBoxTrim text_box_trim "text-box-trim": TextBoxTrim = TextBoxTrim::None, Layout;
                ObjectFit object_fit "object-fit": ObjectFit = ObjectFit::Fill, Paint;
                ObjectPosition object_position "object-position":
                    SpecifiedPosition => Position = Position::percent(50.0, 50.0), Paint;
                Content content "content": Content<Image<Specified>> => Content = Content::Normal, Rebuild;
                CounterReset counter_reset "counter-reset":
                    CounterChanges<0> => NoneOrList<CounterChange, false> = NoneOrList::none(), Rebuild;
                CounterIncrement counter_increment "counter-increment":
                    CounterChanges<1> => NoneOrList<CounterChange, false> = NoneOrList::none(), Rebuild;
                CounterSet counter_set "counter-set":
                    CounterChanges<0> => NoneOrList<CounterChange, false> = NoneOrList::none(), Rebuild;
                Page page "page": AutoOr<CustomIdent> = AutoOr::Auto, Layout;
            }

            reset SizeGroup size {
                Width width "width": MainSize => BoxSize = BoxSize::AUTO, Layout, quirky;
                Height height "height": MainSize => BoxSize = BoxSize::AUTO, Layout, quirky;
                MinWidth min_width "min-width": MainSize => BoxSize = BoxSize::AUTO, Layout, quirky;
                MinHeight min_height "min-height": MainSize => BoxSize = BoxSize::AUTO, Layout, quirky;
                MaxWidth max_width "max-width": MaxSize => BoxSize = BoxSize::NONE, Layout, quirky;
                MaxHeight max_height "max-height": MaxSize => BoxSize = BoxSize::NONE, Layout, quirky;
                AspectRatio aspect_ratio "aspect-ratio": AspectRatio<Specified> => AspectRatio = AspectRatio::AUTO, Layout;
                ContainIntrinsicWidth contain_intrinsic_width "contain-intrinsic-width":
                    IntrinsicSize<Specified> => IntrinsicSize = IntrinsicSize::NONE, Layout;
                ContainIntrinsicHeight contain_intrinsic_height "contain-intrinsic-height":
                    IntrinsicSize<Specified> => IntrinsicSize = IntrinsicSize::NONE, Layout;
            }

            reset SpacingGroup spacing {
                MarginTop margin_top "margin-top":
                    AutoOr<MarginLength> => AutoOr<LengthOrPercentage> = AutoOr::Value(LengthOrPercentage::ZERO), Layout,
                    quirky;
                MarginRight margin_right "margin-right":
                    AutoOr<MarginLength> => AutoOr<LengthOrPercentage> = AutoOr::Value(LengthOrPercentage::ZERO), Layout,
                    quirky;
                MarginBottom margin_bottom "margin-bottom":
                    AutoOr<MarginLength> => AutoOr<LengthOrPercentage> = AutoOr::Value(LengthOrPercentage::ZERO), Layout,
                    quirky;
                MarginLeft margin_left "margin-left":
                    AutoOr<MarginLength> => AutoOr<LengthOrPercentage> = AutoOr::Value(LengthOrPercentage::ZERO), Layout,
                    quirky;
                PaddingTop padding_top "padding-top":
                    NonNegative<LengthPercentage> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout, quirky;
                PaddingRight padding_right "padding-right":
                    NonNegative<LengthPercentage> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout, quirky;
                PaddingBottom padding_bottom "padding-bottom":
                    NonNegative<LengthPercentage> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout, quirky;
                PaddingLeft padding_left "padding-left":
                    NonNegative<LengthPercentage> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout, quirky;
                Top top "top": AutoOr<InsetLength> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout, quirky;
                Right right "right": AutoOr<InsetLength> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout, quirky;
                Bottom bottom "bottom": AutoOr<InsetLength> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout, quirky;
                Left left "left": AutoOr<InsetLength> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout, quirky;
                MarginTrim margin_trim "margin-trim": MarginTrim = MarginTrim::None, Layout;
            }

            reset BorderGroup border {
                BorderTopWidth border_top_width "border-top-width": LineWidth => Px = Px(3.0), Layout, quirky, own;
                BorderRightWidth border_right_width "border-right-width": LineWidth => Px = Px(3.0), Layout, quirky, own;
                BorderBottomWidth border_bottom_width "border-bottom-width": LineWidth => Px = Px(3.0), Layout, quirky, own;
                BorderLeftWidth border_left_width "border-left-width": LineWidth => Px = Px(3.0), Layout, quirky, own;
                BorderTopStyle border_top_style "border-top-style": BorderStyle = BorderStyle::None, Layout;
                BorderRightStyle border_right_style "border-right-style": BorderStyle = BorderStyle::None, Layout;
                BorderBottomStyle border_bottom_style "border-bottom-style": BorderStyle = BorderStyle::None, Layout;
                BorderLeftStyle border_left_style "border-left-style": BorderStyle = BorderStyle::None, Layout;
                BorderTopColor border_top_color "border-top-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint, quirky;
                BorderRightColor border_right_color "border-right-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint, quirky;
                BorderBottomColor border_bottom_color "border-bottom-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint, quirky;
                BorderLeftColor border_left_color "border-left-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint, quirky;
                BorderTopLeftRadius border_top_left_radius "border-top-left-radius":
                    Pair<NonNegative<LengthPercentage>> => Pair<LengthOrPercentage> = Pair::both(LengthOrPercentage::ZERO), Paint;
                BorderTopRightRadius border_top_right_radius "border-top-right-radius":
                    Pair<NonNegative<LengthPercentage>> => Pair<LengthOrPercentage> = Pair::both(LengthOrPercentage::ZERO), Paint;
                BorderBottomRightRadius border_bottom_right_radius "border-bottom-right-radius":
                    Pair<NonNegative<LengthPercentage>> => Pair<LengthOrPercentage> = Pair::both(LengthOrPercentage::ZERO), Paint;
                BorderBottomLeftRadius border_bottom_left_radius "border-bottom-left-radius":
                    Pair<NonNegative<LengthPercentage>> => Pair<LengthOrPercentage> = Pair::both(LengthOrPercentage::ZERO), Paint;
                BorderImageSource border_image_source "border-image-source":
                    NoneOr<Image<Specified>> => NoneOr<Image> = NoneOr::None, Paint;
                BorderImageSlice border_image_slice "border-image-slice":
                    BorderImageSlice<SpecifiedSlice> => BorderImageSlice = BorderImageSlice::INITIAL, Paint;
                BorderImageWidth border_image_width "border-image-width":
                    FourSides<NonNegative<BorderImageWidth<Specified>>> => FourSides<BorderImageWidth>
                        = FourSides::all(BorderImageWidth::Number(1.0)), Paint;
                BorderImageOutset border_image_outset "border-image-outset":
                    FourSides<NonNegative<BorderImageOutset<Specified>>> => FourSides<BorderImageOutset>
                        = FourSides::all(BorderImageOutset::Number(0.0)), Paint;
                BorderImageRepeat border_image_repeat "border-image-repeat":
                    BorderImageRepeat = Pair::both(BorderImageFill::Stretch), Paint;
                OutlineWidth outline_width "outline-width": LineWidth => Px = Px(3.0), Paint;
                OutlineStyle outline_style "outline-style": OutlineStyle = OutlineStyle::None, Paint;
                OutlineColor outline_color "outline-color": OutlineColor => Color = Color::CurrentColor, Paint;
                OutlineOffset outline_offset "outline-offset": OutlineGap => Px = Px(0.0), Paint;
            }

            reset BackgroundGroup background {
                BackgroundColor background_color "background-color":
                    SpecifiedColor => Color = Color::TRANSPARENT, Paint, quirky;
                BackgroundImage background_image "background-image":
                    Layers<NoneOr<Image<Specified>>> => Layers<NoneOr<Image>> = Layers::one(NoneOr::None), Paint;
                BackgroundPositionX background_position_x "background-position-x":
                    Layers<PositionX> => Layers<LengthOrPercentage> = Layers::one(LengthOrPercentage::Percentage(0.0)), Paint;
                BackgroundPositionY background_position_y "background-position-y":
                    Layers<PositionY> => Layers<LengthOrPercentage> = Layers::one(LengthOrPercentage::Percentage(0.0)), Paint;
                BackgroundSize background_size "background-size":
                    Layers<BackgroundSize<Specified>> => Layers<BackgroundSize> = Layers::one(BackgroundSize::AUTO), Paint;
                BackgroundRepeat background_repeat "background-repeat":
                    Layers<RepeatStyle> = Layers::one(RepeatStyle::REPEAT), Paint;
                BackgroundAttachment background_attachment "background-attachment":
                    Layers<Attachment> = Layers::one(Attachment::Scroll), Paint;
                BackgroundOrigin background_origin "background-origin":
                    Layers<SpecifiedBackgroundOrigin> => Layers<BackgroundOrigin> = Layers::one(BackgroundOrigin::PaddingBox), Paint;
                BackgroundClip background_clip "background-clip":
                    Layers<SpecifiedBackgroundClip> => Layers<BackgroundClip> = Layers::one(BackgroundClip::BorderBox), Paint;
                BackgroundBlendMode background_blend_mode "background-blend-mode":
                    Layers<BackgroundBlendMode> => Layers<BlendMode> = Layers::one(BlendMode::Normal), Paint;
            }

            reset MaskGroup mask {
                MaskImage mask_image "mask-image":
                    Layers<NoneOr<Image<Specified>>> => Layers<NoneOr<Image>> = Layers::one(NoneOr::None), Paint;
                MaskPositionX mask_position_x "-webkit-mask-position-x":
                    Layers<PositionX> => Layers<LengthOrPercentage> = Layers::one(LengthOrPercentage::Percentage(0.0)), Paint;
                MaskPositionY mask_position_y "-webkit-mask-position-y":
                    Layers<PositionY> => Layers<LengthOrPercentage> = Layers::one(LengthOrPercentage::Percentage(0.0)), Paint;
                MaskSize mask_size "mask-size":
                    Layers<BackgroundSize<Specified>> => Layers<BackgroundSize> = Layers::one(BackgroundSize::AUTO), Paint;
                MaskRepeat mask_repeat "mask-repeat": Layers<RepeatStyle> = Layers::one(RepeatStyle::REPEAT), Paint;
                MaskOrigin mask_origin "mask-origin":
                    Layers<SpecifiedMaskOrigin> => Layers<MaskOrigin> = Layers::one(MaskOrigin::BorderBox), Paint;
                MaskClip mask_clip "mask-clip":
                    Layers<SpecifiedMaskClip> => Layers<MaskClip> = Layers::one(MaskClip::BorderBox), Paint;
                MaskComposite mask_composite "mask-composite":
                    Layers<SpecifiedMaskComposite> => Layers<MaskCompositeValue> = Layers::one(MaskCompositeValue::Add), Paint;
                MaskMode mask_mode "mask-mode": Layers<MaskMode> = Layers::one(MaskMode::MatchSource), Paint;
                MaskType mask_type "mask-type": MaskType = MaskType::Luminance, Paint;
            }

            reset AlignGroup align {
                AlignContent align_content "align-content": AlignContent => Alignment = Alignment::NORMAL, Layout;
                JustifyContent justify_content "justify-content": JustifyContent => Alignment = Alignment::NORMAL, Layout;
                AlignItems align_items "align-items": AlignItems => Alignment = Alignment::NORMAL, Layout;
                JustifyItems justify_items "justify-items": JustifyItems => Alignment = Alignment::NORMAL, Layout;
                AlignSelf align_self "align-self": AlignSelf => Alignment = Alignment::AUTO, Layout;
                JustifySelf justify_self "justify-self": JustifySelf => Alignment = Alignment::AUTO, Layout;
                FlexDirection flex_direction "flex-direction": FlexDirection = FlexDirection::Row, Layout;
                FlexWrap flex_wrap "flex-wrap": FlexWrap = FlexWrap::Nowrap, Layout;
                FlexGrow flex_grow "flex-grow": NonNegative<Number> => f32 = 0.0, Layout;
                FlexShrink flex_shrink "flex-shrink": NonNegative<Number> => f32 = 1.0, Layout;
                FlexBasis flex_basis "flex-basis": FlexBasis => BoxSize = BoxSize::AUTO, Layout;
                Order order "order": Integer => i32 = 0, Layout;
                RowGap row_gap "row-gap":
                    NormalOr<NonNegative<LengthPercentage>> => NormalOr<LengthOrPercentage> = NormalOr::Normal, Layout;
                ColumnGap column_gap "column-gap":
                    NormalOr<NonNegative<LengthPercentage>> => NormalOr<LengthOrPercentage> = NormalOr::Normal, Layout;
                WebkitBoxOrient box_orient "-webkit-box-orient":
                    Legacy<BoxOrient> => BoxOrient = BoxOrient::Horizontal, Layout;
                WebkitBoxDirection box_direction "-webkit-box-direction": BoxDirection = BoxDirection::Normal, Layout;
                WebkitBoxAlign box_align "-webkit-box-align": BoxAlign = BoxAlign::Stretch, Layout;
                WebkitBoxPack box_pack "-webkit-box-pack": BoxPack = BoxPack::Start, Layout;
                WebkitBoxFlex box_flex "-webkit-box-flex": Number => f32 = 0.0, Layout;
                WebkitBoxOrdinalGroup box_ordinal_group "-webkit-box-ordinal-group": AtLeastOne<Integer> => i32 = 1, Layout;
                WebkitLineClamp line_clamp "-webkit-line-clamp":
                    NoneOr<AtLeastOne<Integer>> => NoneOr<i32> = NoneOr::None, Layout;
            }

            reset GridGroup grid {
                GridTemplateColumns grid_template_columns "grid-template-columns":
                    SpecifiedGridTemplate => GridTemplate = GridTemplate::None, Layout;
                GridTemplateRows grid_template_rows "grid-template-rows":
                    SpecifiedGridTemplate => GridTemplate = GridTemplate::None, Layout;
                GridTemplateAreas grid_template_areas "grid-template-areas":
                    NoneOr<Arc<TemplateAreas>> = NoneOr::None, Layout;
                GridAutoColumns grid_auto_columns "grid-auto-columns":
                    AutoTracks<SpecifiedTrackSize> => AutoTracks = AutoTracks::auto(), Layout;
                GridAutoRows grid_auto_rows "grid-auto-rows":
                    AutoTracks<SpecifiedTrackSize> => AutoTracks = AutoTracks::auto(), Layout;
                GridAutoFlow grid_auto_flow "grid-auto-flow": GridAutoFlow = GridAutoFlow::ROW, Layout;
                GridRowStart grid_row_start "grid-row-start": GridLine<Specified> => GridLine = GridLine::Auto, Layout;
                GridRowEnd grid_row_end "grid-row-end": GridLine<Specified> => GridLine = GridLine::Auto, Layout;
                GridColumnStart grid_column_start "grid-column-start": GridLine<Specified> => GridLine = GridLine::Auto, Layout;
                GridColumnEnd grid_column_end "grid-column-end": GridLine<Specified> => GridLine = GridLine::Auto, Layout;
            }

            reset ColumnsGroup columns {
                ColumnCount column_count "column-count":
                    AutoOr<Amount<{ u16::MAX as i32 }>> => AutoOr<i32> = AutoOr::Auto, Rebuild;
                ColumnWidth column_width "column-width": AutoOr<NonNegative<Length>> => AutoOr<Px> = AutoOr::Auto, Rebuild;
                ColumnFill column_fill "column-fill": ColumnFill = ColumnFill::Balance, Layout;
                ColumnSpan column_span "column-span": ColumnSpan = ColumnSpan::None, Rebuild;
                ColumnRuleWidth column_rule_width "column-rule-width": LineWidth => Px = Px(3.0), Paint;
                ColumnRuleStyle column_rule_style "column-rule-style": BorderStyle = BorderStyle::None, Paint;
                ColumnRuleColor column_rule_color "column-rule-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint;
                // Con las columnas porque las usa muy poca gente y, mientras sea así, no ocupan nada en ningún estilo.
                AnchorName anchor_names "anchor-name": AnchorNames = NoneOrList::none(), Layout;
                AnchorScope anchor_scope "anchor-scope": AnchorScope = AnchorScope::None, Layout;
                PositionAnchor position_anchor "position-anchor": PositionAnchor = PositionAnchor::Normal, Layout;
                PositionArea position_area "position-area": NoneOr<PositionArea> = NoneOr::None, Layout;
                PositionTryOrder position_try_order "position-try-order":
                    PositionTryOrder = PositionTryOrder::Normal, Layout;
                PositionTryFallbacks position_try_fallbacks "position-try-fallbacks":
                    TryFallbacks = NoneOrList::none(), Layout;
                PositionVisibility position_visibility "position-visibility":
                    PositionVisibility = PositionVisibility::INITIAL, Layout;
            }

            reset DecorationGroup decoration {
                TextDecorationLine text_decoration_line "text-decoration-line":
                    TextDecorationLine = TextDecorationLine::NONE, Paint;
                TextDecorationStyle text_decoration_style "text-decoration-style":
                    TextDecorationStyle = TextDecorationStyle::Solid, Paint;
                TextDecorationColor text_decoration_color "text-decoration-color":
                    SpecifiedColor => Color = Color::CurrentColor, Paint;
                TextDecorationThickness text_decoration_thickness "text-decoration-thickness":
                    TextDecorationThickness<Specified> => TextDecorationThickness = TextDecorationThickness::Auto, Paint;
            }

            reset EffectsGroup effects {
                Opacity opacity "opacity": Alpha => f32 = 1.0, Paint;
                MixBlendMode mix_blend_mode "mix-blend-mode": BlendMode = BlendMode::Normal, Paint;
                Filter filter "filter": NoneOrList<SpecifiedFilter, false> => Filters = NoneOrList::none(), Paint;
                BackdropFilter backdrop_filter "backdrop-filter":
                    NoneOrList<SpecifiedFilter, false> => Filters = NoneOrList::none(), Paint;
                BoxShadow box_shadow "box-shadow": NoneOrList<BoxShadow, true> => Shadows = NoneOrList::none(), Paint;
                ClipPath clip_path "clip-path": SpecifiedClipPath => ClipPath = ClipPath::None, Paint;
                Clip clip "clip": AutoOr<ClipRect<Specified>> => AutoOr<ClipRect> = AutoOr::Auto, Paint, quirky;
                ShapeOutside shape_outside "shape-outside": SpecifiedShapeOutside => ShapeOutside = ShapeOutside::None, Layout;
                ShapeMargin shape_margin "shape-margin":
                    NonNegative<LengthPercentage> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                ShapeImageThreshold shape_image_threshold "shape-image-threshold": Alpha => f32 = 0.0, Layout;
                WillChange will_change "will-change": WillChange = WillChange::auto(), Paint;
            }

            reset TransformGroup transform {
                Transform transform "transform": Transform<Specified> => Transform = NoneOrList::none(), Paint;
                TransformOrigin transform_origin "transform-origin":
                    SpecifiedOrigin => TransformOrigin = TransformOrigin::CENTER, Paint;
                TransformStyle transform_style "transform-style": TransformStyle = TransformStyle::Flat, Paint;
                TransformBox transform_box "transform-box": TransformBox = TransformBox::ViewBox, Paint;
                Translate translate "translate": NoneOr<Translate<Specified>> => NoneOr<Translate> = NoneOr::None, Paint;
                Rotate rotate "rotate": NoneOr<SpecifiedRotate> => NoneOr<Rotate> = NoneOr::None, Paint;
                Scale scale "scale": NoneOr<Scale<Specified>> => NoneOr<Scale> = NoneOr::None, Paint;
                Perspective perspective "perspective": NoneOr<PerspectiveLength> => NoneOr<Px> = NoneOr::None, Paint;
                PerspectiveOrigin perspective_origin "perspective-origin":
                    SpecifiedPosition => Position = Position::percent(50.0, 50.0), Paint;
                BackfaceVisibility backface_visibility "backface-visibility":
                    BackfaceVisibility = BackfaceVisibility::Visible, Paint;
            }

            reset MotionGroup motion {
                AnimationName animation_name "animation-name":
                    Layers<AnimationName> = Layers::one(AnimationName(Option::None)), None;
                AnimationDuration animation_duration "animation-duration":
                    Layers<AnimationDuration> => Layers<Seconds> = Layers::one(Seconds(0.0)), None;
                AnimationTimingFunction animation_timing_function "animation-timing-function":
                    Layers<SpecifiedEasing> => Layers<Easing> = Layers::one(Easing::EASE), None;
                AnimationDelay animation_delay "animation-delay":
                    Layers<Time> => Layers<Seconds> = Layers::one(Seconds(0.0)), None;
                AnimationIterationCount animation_iteration_count "animation-iteration-count":
                    Layers<SpecifiedIterationCount> => Layers<IterationCount> = Layers::one(IterationCount(1.0)), None;
                AnimationDirection animation_direction "animation-direction":
                    Layers<AnimationDirection> = Layers::one(AnimationDirection::Normal), None;
                AnimationFillMode animation_fill_mode "animation-fill-mode":
                    Layers<AnimationFillMode> = Layers::one(AnimationFillMode::None), None;
                AnimationPlayState animation_play_state "animation-play-state":
                    Layers<AnimationPlayState> = Layers::one(AnimationPlayState::Running), None;
                AnimationComposition animation_composition "animation-composition":
                    Layers<AnimationComposition> = Layers::one(AnimationComposition::Replace), None;
                TransitionProperty transition_property "transition-property":
                    TransitionProperties => Layers<TransitionProperty> = Layers::one(TransitionProperty::all()), None;
                TransitionDuration transition_duration "transition-duration":
                    Layers<NonNegative<Time>> => Layers<Seconds> = Layers::one(Seconds(0.0)), None;
                TransitionTimingFunction transition_timing_function "transition-timing-function":
                    Layers<SpecifiedEasing> => Layers<Easing> = Layers::one(Easing::EASE), None;
                TransitionDelay transition_delay "transition-delay":
                    Layers<Time> => Layers<Seconds> = Layers::one(Seconds(0.0)), None;
                TransitionBehavior transition_behavior "transition-behavior":
                    Layers<TransitionBehavior> = Layers::one(TransitionBehavior::Normal), None;
            }

            reset ScrollGroup scroll {
                ScrollBehavior scroll_behavior "scroll-behavior": ScrollBehavior = ScrollBehavior::Auto, None;
                ScrollSnapType scroll_snap_type "scroll-snap-type": NoneOr<ScrollSnapType> = NoneOr::None, Layout;
                ScrollSnapAlign scroll_snap_align "scroll-snap-align": ScrollSnapAlign = Pair::both(SnapAlign::None), Layout;
                ScrollSnapStop scroll_snap_stop "scroll-snap-stop": ScrollSnapStop = ScrollSnapStop::Normal, None;
                ScrollMarginTop scroll_margin_top "scroll-margin-top": Length => Px = Px(0.0), None;
                ScrollMarginRight scroll_margin_right "scroll-margin-right": Length => Px = Px(0.0), None;
                ScrollMarginBottom scroll_margin_bottom "scroll-margin-bottom": Length => Px = Px(0.0), None;
                ScrollMarginLeft scroll_margin_left "scroll-margin-left": Length => Px = Px(0.0), None;
                ScrollPaddingTop scroll_padding_top "scroll-padding-top":
                    AutoOr<NonNegative<LengthPercentage>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, None;
                ScrollPaddingRight scroll_padding_right "scroll-padding-right":
                    AutoOr<NonNegative<LengthPercentage>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, None;
                ScrollPaddingBottom scroll_padding_bottom "scroll-padding-bottom":
                    AutoOr<NonNegative<LengthPercentage>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, None;
                ScrollPaddingLeft scroll_padding_left "scroll-padding-left":
                    AutoOr<NonNegative<LengthPercentage>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, None;
                OverscrollBehaviorX overscroll_behavior_x "overscroll-behavior-x":
                    OverscrollBehavior = OverscrollBehavior::Auto, None;
                OverscrollBehaviorY overscroll_behavior_y "overscroll-behavior-y":
                    OverscrollBehavior = OverscrollBehavior::Auto, None;
                OverflowAnchor overflow_anchor "overflow-anchor": OverflowAnchor = OverflowAnchor::Auto, Paint;
                ScrollbarWidth scrollbar_width "scrollbar-width": ScrollbarWidth = ScrollbarWidth::Auto, Layout;
                ScrollbarGutter scrollbar_gutter "scrollbar-gutter": ScrollbarGutter = ScrollbarGutter::AUTO, Layout;
                TouchAction touch_action "touch-action": SpecifiedTouchAction => TouchAction = TouchAction::AUTO, None;
                Resize resize "resize": Legacy<Resize> => Resize = Resize::None, Paint;
                Appearance appearance "appearance": Appearance = Appearance::None, Layout;
                FieldSizing field_sizing "field-sizing": FieldSizing = FieldSizing::Fixed, Layout;
                WebkitUserDrag user_drag "-webkit-user-drag": UserDrag = UserDrag::Auto, None;
            }

            reset GeometryGroup geometry {
                Cx cx "cx": SvgCoordinate => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                Cy cy "cy": SvgCoordinate => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                R r "r": NonNegative<SvgCoordinate> => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                Rx rx "rx": AutoOr<NonNegative<SvgCoordinate>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout;
                Ry ry "ry": AutoOr<NonNegative<SvgCoordinate>> => AutoOr<LengthOrPercentage> = AutoOr::Auto, Layout;
                X x "x": SvgCoordinate => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                Y y "y": SvgCoordinate => LengthOrPercentage = LengthOrPercentage::ZERO, Layout;
                D d "d": NoneOr<SpecifiedPathFunction> => NoneOr<PathFunction> = NoneOr::None, Layout;
                StopColor stop_color "stop-color": SpecifiedColor => Color = Color::BLACK, Paint;
                StopOpacity stop_opacity "stop-opacity": Alpha => f32 = 1.0, Paint;
                FloodColor flood_color "flood-color": SpecifiedColor => Color = Color::BLACK, Paint;
                FloodOpacity flood_opacity "flood-opacity": Alpha => f32 = 1.0, Paint;
                LightingColor lighting_color "lighting-color":
                    SpecifiedColor => Color = Color::Absolute(AbsoluteColor::rgba(1.0, 1.0, 1.0, 1.0)), Paint;
                VectorEffect vector_effect "vector-effect": VectorEffect = VectorEffect::None, Paint;
            }
        }
    };
}

pub(crate) use with_longhands;
