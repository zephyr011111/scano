use super::*;
use image::Rgba;

fn line(x:f32,y:f32,w:f32,text:&str) -> OcrLine {
    OcrLine { bbox:RectF { x,y,w,h:20. }, text:text.into(), confidence:1. }
}

fn white() -> RgbaImage { RgbaImage::from_pixel(320,120,Rgba([255;4])) }

#[test]
fn reading_order_and_alignment() {
    for (x,w,align) in [(10.,140.,TextAlign::Left),(25.,110.,TextAlign::Center),
        (30.,120.,TextAlign::Right),(50.,120.,TextAlign::Left)] {
        let p = cluster_lines_to_paragraphs(vec![line(10.,35.,140.,"second"),
            line(x,10.,w,"first")],&white());
        assert_eq!(p.len(),1);
        assert_eq!(p[0].source_text,"first second");
        assert_eq!(p[0].style.align,align);
    }
}

#[test]
fn separate_blocks() {
    let first=line(10.,10.,100.,"title");
    let mut large=line(10.,34.,100.,"large");
    large.bbox.h=26.;
    for other in [large,line(140.,34.,100.,"column"),line(10.,48.,100.,"gap"),
        line(10.,26.,100.,"overlap"),line(10.,34.,180.,"body"),line(10.,34.,100.,"1. item"),
        line(10.,34.,100.,"• item"),line(10.,34.,100.,"[X] done"),
        line(10.,34.,100.,"【条目】item")] {
        assert_eq!(cluster_lines_to_paragraphs(vec![first.clone(),other],&white()).len(),2);
    }
    let mut img=white();
    for x in 10..110 { img[(x,32)]=Rgba([0,0,0,255]); }
    assert_eq!(cluster_lines_to_paragraphs(vec![first,line(10.,35.,100.,"cell")],&img).len(),2);
}

#[test]
fn erase_and_recover_color() {
    for gradient in [false,true] {
        let mut img=RgbaImage::from_fn(160,80,|_,y| {
            let v=if gradient { 140+ y as u8 } else { 255 };
            Rgba([v,v,v,255])
        });
        let clean=img.clone();
        for x in 20..80 { img[(x,20)]=Rgba([15,10,40,255]); }
        let mut p=cluster_lines_to_paragraphs(vec![line(10.,10.,100.,"text")],&img);
        let base=analyze_and_inpaint(&img,&mut p);
        assert_eq!(base,clean);
        assert_eq!(p[0].style.fg_color,[15,10,40,255]);
        assert!(!p[0].style.needs_stroke);
    }
}

#[test]
fn texture_and_clipping() {
    let img=RgbaImage::from_fn(64,64,|x,y| {
        let c=if (x+y)%2==0 { 120 } else { 180 };
        Rgba([c,c,c,255])
    });
    let mut p=cluster_lines_to_paragraphs(vec![line(-2.,0.,80.,"edge")],&img);
    let base=analyze_and_inpaint(&img,&mut p);
    assert!(p[0].style.needs_stroke);
    assert_eq!(base[(12,30)],img[(12,30)]);
}

#[test]
fn readable_on_all_grays() {
    for level in 0..=255 {
        let bg=[level,level,level,255];
        assert!(contrast_ratio(ensure_wcag_contrast(bg,bg),bg)>=4.5);
    }
}

#[test]
fn raster_and_select_utf8() {
    let img=Arc::new(white());
    let mut p=cluster_lines_to_paragraphs(vec![line(10.,10.,200.,"a"),
        line(10.,37.,200.,"b")],&img);
    p[0].translated_text="Café\nRust".into();
    let session=render_session(img,p,&mut FontSystem::new(),&mut SwashCache::new());
    assert_ne!(session.rendered_image,session.inpainted_image);
    let p=&session.paragraphs[0];
    assert_eq!(p.glyph_hitboxes.len(),8);
    for (i,h) in p.glyph_hitboxes.iter().enumerate() {
        let r=h.rect;
        assert_eq!(hit_test(p,r.x+r.w/2.,r.y+r.h/2.),Some(i));
    }
    let s=TextSelection { start_para_id:p.id,start_char_idx:5,end_para_id:p.id,end_char_idx:3 };
    assert_eq!(slice_selected_text(p,&s),Some("é\nRu"));
    assert_eq!(slice_selected_paragraphs(&session.paragraphs,&s).as_deref(),Some("é\nRu"));
}

#[test]
fn multi_paragraph_forward_and_reverse_selection() {
    let img = Arc::new(white());
    let mut ps = cluster_lines_to_paragraphs(
        vec![line(10., 10., 160., "a"), line(10., 90., 160., "b")],
        &img,
    );
    assert_eq!(ps.len(), 2);
    ps[0].translated_text = "第一段文字".into();
    ps[1].translated_text = "第二段内容".into();
    let session = render_session(img, ps, &mut FontSystem::new(), &mut SwashCache::new());
    let p0 = &session.paragraphs[0];
    let p1 = &session.paragraphs[1];

    // Forward across paragraphs: "段文字\n第二段"
    let fwd = TextSelection {
        start_para_id: p0.id,
        start_char_idx: 2,
        end_para_id: p1.id,
        end_char_idx: 2,
    };
    assert_eq!(
        slice_selected_paragraphs(&session.paragraphs, &fwd).as_deref(),
        Some("段文字\n第二段")
    );

    // Reverse across paragraphs gives the exact same reading-order slice
    let rev = TextSelection {
        start_para_id: p1.id,
        start_char_idx: 2,
        end_para_id: p0.id,
        end_char_idx: 2,
    };
    assert_eq!(
        slice_selected_paragraphs(&session.paragraphs, &rev).as_deref(),
        Some("段文字\n第二段")
    );
}

#[test]
fn overflow_stops_before_next_block() {
    let img=white();
    let mut p=cluster_lines_to_paragraphs(vec![line(10.,10.,60.,"a"),
        line(10.,40.,60.,"• b")],&img);
    p[0].translated_text="long text ".repeat(30);
    layout_and_rasterize(&img,&mut p,&mut FontSystem::new(),&mut SwashCache::new());
    assert!(p[0].style.is_truncated);
    assert_eq!(p[0].render_bbox.bottom(),36.);
    assert_eq!(p[0].style.fitted_font_size,11.);
}

#[test]
fn short_translation_enlarges_and_stays_inside_block() {
    let img = white();
    let lines = (0..4).map(|i| line(10.,10.+24.*i as f32,300.,"A line of English text")).collect();
    let mut blocks = cluster_lines_to_paragraphs(lines,&img);
    assert_eq!(blocks.len(),1);
    blocks[0].translated_text = "这是十个汉字的短译文".into();
    layout_and_rasterize(&img,&mut blocks,&mut FontSystem::new(),&mut SwashCache::new());
    let p = &blocks[0];
    assert!(p.style.fitted_font_size > p.style.orig_font_size);
    assert_eq!(p.glyph_hitboxes.len(),10);
    let r = p.render_bbox;
    for hit in &p.glyph_hitboxes {
        let b = hit.rect;
        assert!(b.x >= r.x && b.y >= r.y && b.right() <= r.right() && b.bottom() <= r.bottom());
    }
    let top = p.glyph_hitboxes.first().unwrap().rect.y;
    assert!((top - r.y - 12.).abs() < 0.01);
}

#[test]
fn five_bullet_list_items_stay_separate_left_aligned_and_top_aligned() {
    let mut img = RgbaImage::from_pixel(480, 420, Rgba([255; 4]));
    let mut lines = Vec::new();
    let starts = [
        "【核心架构】First item full line text here",
        "【排版引擎】Second item full line text here",
        "Plain bullet item without bracket prefix",
        "【渲染管线】Fourth item full line text here",
        "Another plain bullet item with dot on left",
    ];
    for (i, head) in starts.iter().enumerate() {
        let y1 = 20. + i as f32 * 64.;
        let y2 = y1 + 24.;
        // Draw a high-contrast bullet dot to the left of the first line of each item.
        for dy in 7..13 {
            for dx in 24..30 {
                img[(dx, y1 as u32 + dy)] = Rgba([20, 20, 20, 255]);
            }
        }
        lines.push(line(44., y1, 360., head));
        lines.push(line(44., y2, 180., "short tail line."));
    }

    let mut blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 5);
    for p in &blocks {
        assert_eq!(p.source_lines.len(), 2);
        assert_eq!(p.style.align, TextAlign::Left);
    }

    let translations = [
        "第一条简短译文",
        "第二条译文稍微长一点点，用于测试多行排版效果",
        "第三条译文非常非常长，需要触发字号自动缩小才能完整放进两行区域内，以此验证同级段落字号归一化逻辑是否能把所有同级列表项统一到一致的字号",
        "第四条简短译文",
        "第五条中等长度的译文内容示例",
    ];
    for (p, tr) in blocks.iter_mut().zip(translations) {
        p.translated_text = tr.into();
    }

    layout_and_rasterize(&img, &mut blocks, &mut FontSystem::new(), &mut SwashCache::new());
    for p in &blocks {
        assert!(p.style.keep_top);
        assert_eq!(p.glyph_hitboxes[0].rect.y, p.source_bbox.y);
    }
}

#[test]
fn two_full_lines_and_short_tail_stays_left_aligned() {
    let img = RgbaImage::from_pixel(400, 140, Rgba([255; 4]));
    let lines = vec![
        line(10., 10., 300., "First full width line of a normal paragraph"),
        line(11., 34., 299., "Second full width line with slight OCR jitter"),
        line(10., 58., 120., "Short tail line."),
    ];
    let blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source_lines.len(), 3);
    assert_eq!(blocks[0].style.align, TextAlign::Left);
}

#[test]
fn ragged_right_mid_sentence_and_same_row_bold_prefix_stay_merged() {
    let img = RgbaImage::from_pixel(520, 460, Rgba([255; 4]));
    // Real Amazon 5-bullet product description: NO trailing periods on any bullet,
    // mid-sentence wrap in bullet 1 ("...upon" -> "application, helping..."),
    // parentheses/hyphens/& in headings, and realistic inter-paragraph pitch (+6px).
    let lines = vec![
        // Bullet 1 (same-row bold prefix + mid-sentence ragged wrap + NO trailing period)
        line(10., 10., 140., "Instant Itch Relief:"),
        line(156., 10., 310., "Immediately stop the urge to scratch. This soothing cream"),
        line(10., 35., 460., "is formulated to relieve burning and intense itching caused by jock itch."),
        line(10., 60., 340., "It provides a cooling effect upon"),
        line(10., 85., 420., "application, helping you get through the day without discomfort"),
        // Bullet 2 (NO trailing period)
        line(10., 116., 450., "Defend Against Bacteria: Maintain proper intimate hygiene with our"),
        line(10., 141., 440., "targeted cream. It acts as an antiseptic barrier against harmful bacteria"),
        line(10., 166., 280., "preventing skin infection recurrence"),
        // Bullet 3 (NO trailing period)
        line(10., 197., 455., "Gentle on Sensitive Areas: Your intimate area needs careful care. Unlike"),
        line(10., 222., 448., "harsh general-purpose creams, our pH-balanced formula reduces redness"),
        line(10., 247., 120., "or irritation"),
        // Bullet 4 (hyphen & ampersand in heading, NO trailing period)
        line(10., 278., 460., "Non-Greasy & Fast-Absorbing: This lightweight cream absorbs quickly into"),
        line(10., 303., 430., "the skin without oily residue, keeping you fresh, dry and comfortable"),
        // Bullet 5 (parentheses & digits in heading, NO trailing period)
        line(10., 334., 458., "Double Value Pack (2x20g): You will receive two 20g tubes so you always"),
        line(10., 359., 445., "have relief on hand for daily use at home or in your gym bag"),
    ];
    let blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 5);
    assert!(blocks[0].source_text.contains("Instant Itch Relief: Immediately"));
    assert!(blocks[0].source_text.contains("upon application, helping"));
    assert!(blocks[0].source_text.ends_with("without discomfort"));
    assert!(blocks[1].source_text.starts_with("Defend Against Bacteria:"));
    assert!(blocks[2].source_text.starts_with("Gentle on Sensitive Areas:"));
    assert!(blocks[3].source_text.starts_with("Non-Greasy & Fast-Absorbing:"));
    assert!(blocks[4].source_text.starts_with("Double Value Pack (2x20g):"));
}

#[test]
fn two_column_layout_does_not_merge_across_gutter() {
    let img = RgbaImage::from_pixel(520, 120, Rgba([255; 4]));
    let lines = vec![
        line(10., 10., 180., "Left column line one"),
        line(240., 10., 180., "Right column line one"),
        line(10., 35., 180., "Left column line two"),
        line(240., 35., 180., "Right column line two"),
    ];
    let blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].source_text.contains("Left column line one Left column line two"));
    assert!(blocks[1].source_text.contains("Right column line one Right column line two"));
}

#[test]
fn hanging_bullet_included_in_first_line_box_merges_with_body() {
    let mut img = RgbaImage::from_pixel(520, 140, Rgba([255; 4]));
    // Draw a bullet dot inside the left side of line 1's bbox (x=12..18, y=16..22).
    for y in 16..22 {
        for x in 12..18 {
            img[(x, y)] = Rgba([20, 20, 20, 255]);
        }
    }
    // Line 1 bbox starts at x=10 (swallowing the bullet), body lines start at x=30.
    let lines = vec![
        line(10., 10., 460., "Defend Against Bacteria: Maintain proper intimate"),
        line(30., 35., 440., "hygiene with our targeted cream. It acts as a barrier"),
        line(30., 60., 280., "preventing skin infection recurrence"),
    ];
    let blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].source_lines.len(), 3);
    assert_eq!(blocks[0].style.align, TextAlign::Left);
    assert!(blocks[0].style.keep_top);
}

#[test]
fn real_dbnet_height_jitter_at_uniform_pitch_stays_five_paragraphs() {
    let img = RgbaImage::from_pixel(520, 725, Rgba([255; 4]));
    let row = |x: f32, y: f32, w: f32, h: f32, text: &str| OcrLine {
        bbox: RectF { x, y, w, h },
        text: text.into(),
        confidence: 1.,
    };
    // Exact DBNet boxes (14px..21px height jitter on the same CSS font size, pitch=24px)
    let lines = vec![
        row(12., 1., 451., 19., "• Instant Itch Relief: Stop the urge to scratch immediately."),
        row(31., 25., 410., 19., "This soothing ointment is formulated to calm burning"),
        row(30., 49., 442., 20., "sensations and intense itching caused by jock itch, thrush,"),
        row(30., 74., 359., 17., "or sweat rash. It provides a cooling effect upon"),
        row(30., 99., 407., 17., "application, helping you get through the day or sleep"),
        row(30., 123., 291., 16., "through the night without discomfort"),
        row(12., 151., 411., 17., "• Defends Against Bacteria: Maintain proper intimate"),
        row(30., 175., 429., 17., "hygiene with our targeted cream. It acts as an antiseptic"),
        row(30., 199., 427., 13., "barrier to fight harmful bacteria and fungi that thrive in"),
        row(30., 223., 442., 18., "warm, damp areas like the groin. Regular use helps create"),
        row(29., 247., 422., 17., "a healthy skin environment and prevents recurring skin"),
        row(29., 270., 81., 19., "infections"),
        row(13., 300., 416., 17., "• Gentle on Sensitive Areas: Your private parts require"),
        row(31., 325., 436., 17., "delicate care. Unlike harsh generic creams, our formula is"),
        row(31., 348., 388., 17., "pH-balanced and specifically designed for the thin,"),
        row(31., 373., 428., 15., "sensitive skin of the intimate zone. It is suitable for both"),
        row(31., 397., 434., 17., "men and women, reducing redness and soreness without"),
        row(30., 422., 218., 17., "causing stinging or irritation"),
        row(13., 448., 462., 19., "• Non-Greasy & Fast Absorbing: This lightweight skin cream"),
        row(30., 475., 398., 17., "absorbs rapidly into the skin, leaving no oily residue"),
        row(30., 498., 420., 18., "behind. You can apply it and get dressed straight away,"),
        row(29., 521., 422., 20., "feeling fresh, dry, and comfortable, whether you are at"),
        row(30., 546., 129., 19., "work or the gym"),
        row(11., 573., 419., 21., "• Double Value Pack (2x20g): You will receive two 20g"),
        row(30., 599., 434., 17., "tubes, ensuring you always have relief at hand. Keep one"),
        row(30., 624., 433., 17., "in your bathroom cabinet for daily routine and the other"),
        row(30., 647., 417., 17., "in your gym bag or travel kit. This practical set ensures"),
        row(31., 673., 389., 14., "consistent treatment to fully clear up irritation and"),
        row(31., 695., 212., 17., "protect your skin long-term"),
    ];
    let blocks = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(blocks.len(), 5);
    assert_eq!(blocks[0].source_lines.len(), 6);
    assert_eq!(blocks[1].source_lines.len(), 6);
    assert_eq!(blocks[2].source_lines.len(), 6);
    assert_eq!(blocks[3].source_lines.len(), 5);
    assert_eq!(blocks[4].source_lines.len(), 6);
    // All 5 paragraphs should have nearly identical orig_font_size anchored to pitch=24px.
    let min_fs = blocks.iter().map(|b| b.style.orig_font_size).fold(f32::INFINITY, f32::min);
    let max_fs = blocks.iter().map(|b| b.style.orig_font_size).fold(0.0_f32, f32::max);
    assert!((max_fs - min_fs) < 0.8, "font sizes drifted: min={min_fs} max={max_fs}");
}

#[test]
fn region_pitch_ignores_fragments_and_large_gaps() {
    let img = white();
    let lines = vec![line(10., 98., 100., "far"), line(10., 32., 100., "second"),
        line(90., 6., 60., "fragment"), line(10., 4., 70., "first")];
    let p = paragraph_from_region(lines, &img).unwrap();
    // Same-baseline fragments ("first" + "fragment") merge into 1 logical line (center_y=15),
    // giving exact pitch 42 - 15 = 27.0 while ignoring the large gap to "far".
    assert_eq!(p.source_lines.len(), 3);
    assert_eq!(p.source_lines[0].text, "first fragment");
    assert_eq!(p.style.source_line_pitch, 27.);
    // Two same-baseline fragments alone merge into 1 line (pitch = 0).
    let single = paragraph_from_region(
        vec![line(90., 6., 60., "fragment"), line(10., 4., 70., "first")],
        &img,
    ).unwrap();
    assert_eq!(single.source_lines.len(), 1);
    assert_eq!(single.style.source_line_pitch, 0.);
    // Two lines with a large gap yield pitch = 0.
    let gapped = paragraph_from_region(
        vec![line(10., 4., 70., "first"), line(10., 98., 100., "far")],
        &img,
    ).unwrap();
    assert_eq!(gapped.style.source_line_pitch, 0.);
}

#[test]
fn wide_pitch_follows_source_then_tightens_before_shrinking() {
    let img = white();
    let mut ps = cluster_lines_to_paragraphs(
        (0..3).map(|i| line(10., 8. + 32. * i as f32, 280., "source")).collect(), &img);
    assert_eq!(ps.len(), 1);
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    // 2 lines relax gently into available box height (84 / 2 = 42 <= 32 * 1.35);
    // 3 lines tighten to 28; 4 lines tighten to 21 without shrinking font size.
    for (text, height) in [("A\nB", 42.), ("A\nB\nC", 28.), ("A\nB\nC\nD", 21.)] {
        ps[0].translated_text = text.into();
        layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
        let p = &ps[0];
        assert_eq!(p.style.source_line_pitch, 32.);
        assert_eq!(p.style.line_height, height);
        assert_eq!(p.style.fitted_font_size, p.style.orig_font_size * 1.38);
        assert!(!p.style.is_truncated);
        assert_eq!(p.glyph_hitboxes[1].rect.y - p.glyph_hitboxes[0].rect.y, height);
    }

    // Single-box integrated region (e.g. Youdao) with `line_height` hint recovers pitch.
    let single = vec![OcrLine {
        bbox: RectF { x: 10., y: 10., w: 280., h: 100. },
        text: "multi line paragraph".into(),
        confidence: 1.,
    }];
    let p = paragraph_from_region_with_line_height(single, Some(20.), &img).unwrap();
    assert_eq!(p.style.source_line_pitch, 20.);
    assert!((p.style.orig_font_size - 13.6).abs() < 0.01);
}

#[test]
fn long_peer_cannot_shrink_short_translation_by_more_than_eight_percent() {
    let img = white();
    let mut ps = cluster_lines_to_paragraphs(vec![line(10., 5., 220., "a"),
        line(10., 30., 220., "b"), line(10., 75., 80., "c")], &img);
    assert_eq!(ps.len(), 2);
    ps[0].translated_text = "A\nB".into();
    ps[1].translated_text = "very long ".repeat(100);
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps[..1], &mut fonts, &mut cache);
    let individual = ps[0].style.fitted_font_size;
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    assert_eq!(ps[1].style.fitted_font_size, 11.);
    assert_eq!(ps[0].style.fitted_font_size, individual * 0.92);
    assert_eq!(ps[0].style.line_height, 22.5);
    assert!(!ps[0].style.is_truncated);
    let mut third = ps[0].clone();
    third.translated_text = "C".into();
    ps.push(third);
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    assert_eq!(ps[0].style.fitted_font_size, individual);
}

#[test]
fn moderate_contrast_preserves_color() {
    let fg = [90, 115, 150, 255];
    let bg = [255; 4];
    assert!((4.5..6.).contains(&contrast_ratio(fg, bg)));
    let adjusted = ensure_wcag_contrast(fg, bg);
    assert!(contrast_ratio(adjusted, bg) >= 6.);
    assert!(0 < adjusted[0] && adjusted[0] < adjusted[1] && adjusted[1] < adjusted[2]);
}

#[test]
fn hanging_bullet_inside_ocr_box_is_preserved_or_redrawn_once() {
    let mut img = white();
    let ink = Rgba([0, 0, 0, 255]);
    for y in 17..23 {
        for x in 14..20 { img[(x, y)] = ink; }
    }
    for x in 35..100 { img[(x, 19)] = ink; }
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    for (source, translation, redraw) in [
        ("• source", "translation", false),
        ("source", "translation", false),
        ("• source", "• translation", true),
    ] {
        let mut ps = cluster_lines_to_paragraphs(vec![line(10., 10., 200., source),
            line(30., 35., 180., "tail")], &img);
        assert_eq!(ps.len(), 1);
        ps[0].translated_text = translation.into();
        let session = render_session(Arc::new(img.clone()), ps, &mut fonts, &mut cache);
        let p = &session.paragraphs[0];
        assert_eq!(session.inpainted_image[(16, 19)], if redraw { Rgba([255; 4]) } else { ink });
        assert_eq!(session.inpainted_image[(60, 19)], Rgba([255; 4]));
        assert_eq!(p.render_bbox.x, if redraw { 10. } else { 30. });
        assert_eq!(p.glyph_hitboxes[0].rect.y, 10.);
        assert_eq!(p.glyph_hitboxes.len(), translation.chars().count());
    }
}

#[test]
fn leading_icon_is_untouched_on_texture_or_inside_another_block() {
    for textured in [false, true] {
        let mut img = RgbaImage::from_fn(200, 80, |x, y| {
            let c = if textured && (x + y) % 2 == 0 { 128 } else { 255 };
            Rgba([c, c, c, 255])
        });
        for x in 23..39 {
            for y in 12..28 { img[(x, y)] = Rgba([255, 120, 0, 255]); }
        }
        let mut ps = cluster_lines_to_paragraphs(vec![line(42., 10., 130., "head"),
            line(20., 35., 100., "tail")], &img);
        assert_eq!(ps.len(), 1);
        ps[0].translated_text = "text".into();
        if !textured {
            ps.push(paragraph_from_region(vec![line(22., 10., 18., "other")], &img).unwrap());
        }
        let base = paint::paint_blocks(&img, &mut ps, true);
        assert_eq!(base[(30, 20)], img[(30, 20)]);
    }
}

#[test]
fn fractional_baselines_round_without_drift_and_clip_at_bottom() {
    let img = white();
    let mut ps = cluster_lines_to_paragraphs(
        (0..4).map(|i| line(10., 5.25 + 24.5 * i as f32, 230., "source")).collect(), &img);
    assert_eq!(ps.len(), 1);
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    ps[0].translated_text = "A\nA\nA".into();
    let out = layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    let p = &ps[0];
    let expected_lh = p.source_bbox.h / 3.0;
    assert!((p.style.line_height - expected_lh).abs() < 0.01);
    let tops: Vec<_> = p.glyph_hitboxes.iter().map(|hit| {
        let r = hit.rect;
        (r.y.ceil() as u32..r.bottom().ceil() as u32)
            .find(|&y| (10..240).any(|x| out[(x, y)] != img[(x, y)])).unwrap()
    }).collect();
    assert_eq!(tops.len(), 3);
    assert!((31..=32).contains(&(tops[1] - tops[0])));
    assert!((62..=63).contains(&(tops[2] - tops[0])));

    ps[0].translated_text = "g\n".repeat(20);
    let out = layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    let p = &ps[0];
    assert!(p.style.is_truncated);
    assert!(p.glyph_hitboxes.iter().all(|hit| hit.rect.bottom() <= p.render_bbox.bottom()));
    for (x, y, pixel) in out.enumerate_pixels() {
        if !p.render_bbox.contains(x as f32, y as f32) {
            assert_eq!(*pixel, img[(x, y)]);
        }
    }
}

#[test]
fn list_prefix_and_column_gutter_detection() {
    let img = white();
    for sample in [
        "1. First item",
        "  23) Second",
        "4）中文编号",
        "5、顿号编号",
        "• bullet",
        "- dash",
        "[x] done",
        "[ ] todo",
        "【标签】内容",
    ] {
        let ps = cluster_lines_to_paragraphs(
            vec![line(10., 10., 180., "Regular intro line"), line(10., 34., 180., sample)],
            &img,
        );
        assert_eq!(ps.len(), 2, "expected list break for {sample:?}");
        assert!(ps[1].style.keep_top, "expected keep_top for {sample:?}");
    }
    for non_list in ["123 apples", "[ab] bracket", "Normal text"] {
        let ps = cluster_lines_to_paragraphs(
            vec![line(10., 10., 180., non_list)],
            &img,
        );
        assert!(!ps[0].style.keep_top, "unexpected keep_top for {non_list:?}");
    }

    let two_col = vec![
        line(10., 10., 90., "Left 1"),
        line(160., 10., 90., "Right 1"),
        line(10., 34., 90., "Left 2"),
        line(160., 34., 90., "Right 2"),
    ];
    assert!(has_internal_column_gutter(&two_col));
    let single_col = vec![
        line(10., 10., 220., "Full width line one"),
        line(10., 34., 220., "Full width line two"),
        line(10., 58., 220., "Full width line three"),
        line(10., 82., 220., "Full width line four"),
    ];
    assert!(!has_internal_column_gutter(&single_col));
}

#[test]
fn multi_paragraph_selection_forward_and_reverse() {
    let mk = |id: u32, y: f32, text: &str| {
        let mut boxes = Vec::new();
        for (i, (off, ch)) in text.char_indices().enumerate() {
            boxes.push(CharHitBox {
                byte_range: off..off + ch.len_utf8(),
                rect: RectF { x: 10. + i as f32 * 10., y, w: 10., h: 16. },
                line_index: 0,
            });
        }
        ParagraphBlock {
            id,
            source_bbox: RectF { x: 10., y, w: 60., h: 16. },
            render_bbox: RectF { x: 10., y, w: 60., h: 16. },
            source_lines: vec![],
            source_text: text.into(),
            translated_text: text.into(),
            style: ParagraphStyle::default(),
            glyph_hitboxes: boxes,
        }
    };
    let ps = vec![mk(0, 10., "你好世界"), mk(1, 40., "测试文本")];
    let fwd = TextSelection { start_para_id: 0, start_char_idx: 2, end_para_id: 1, end_char_idx: 1 };
    let rev = TextSelection { start_para_id: 1, start_char_idx: 1, end_para_id: 0, end_char_idx: 2 };
    assert_eq!(slice_selected_paragraphs(&ps, &fwd).as_deref(), Some("世界\n测试"));
    assert_eq!(slice_selected_paragraphs(&ps, &rev).as_deref(), Some("世界\n测试"));
    assert_eq!(hit_test_nearest(&ps, 25., 15.), Some((0, 1)));
    assert_eq!(hit_test_nearest(&ps, 15., 38.), Some((1, 0)));
}

#[test]
fn structured_headings_and_bracketed_prefixes() {
    // Standalone headings (is_heading = true)
    for h in [
        "【注意事项】",
        "【核心优势】快速上手",
        "[Core Features]",
        "「重要提示」",
        "第一章 系统架构",
        "第3节 安装说明",
        "一、产品简介",
        "（一）使用场景",
        "1.1 核心原理",
        "Chapter 2 Architecture",
        "## 配置说明",
        "KEY FEATURES",
    ] {
        assert!(is_explicit_heading_line(h), "expected heading: {h}");
    }

    // Inline bracketed prefix with body prose (bold_prefix = true, not whole-paragraph heading),
    // including OCR full/half-width mixed brackets and longer English product bullet labels.
    for p in [
        "【核心优势】使用本地识别模型可显著加快截图识别速度，并且无需联网即可使用。",
        "[Tip] Press Ctrl+Q to trigger screenshot translation immediately.",
        "「注意」：请先保存配置后再切换引擎。",
        "【Extra Loud Twin Bell] Wake up reliably every morning with this loud alarm clock.",
        "[Silent Non-Ticking】 Enjoy uninterrupted peaceful sleep with a silent sweep movement.",
        "【Waterproof & Dustproof Outdoor Design】 Built to handle harsh environments effortlessly.",
    ] {
        assert!(!is_explicit_heading_line(p), "body paragraph should not be whole heading: {p}");
        assert!(has_strong_bold_prefix(p), "expected bold_prefix: {p}");
        assert!(bracket_prefix_end(p).is_some());
    }

    // False-positive guards: numeric citations, ordinary sentences, single-number prose lists
    for non in [
        "[1] Reference paper title goes here.",
        "这是一段包含【高亮词】但不在段首的普通正文。",
        "普通的一句完整陈述句。",
        "1. 普通正文列表项，不应该被当成章节小标题。",
    ] {
        assert!(!is_explicit_heading_line(non), "should not be heading: {non}");
        assert!(!has_strong_bold_prefix(non), "should not be bold_prefix: {non}");
    }
}

#[test]
fn two_line_right_and_center_titles_keep_alignment_without_gutter_leak() {
    let img = RgbaImage::from_pixel(520, 160, Rgba([255; 4]));
    // Night-light ad title: right-aligned 2 lines (right edge ~410, first_indent=71).
    let l0 = OcrLine { bbox: RectF { x: 101., y: 28., w: 310., h: 28. }, text: "DESIGNED FOR".into(), confidence: 1. };
    let l1 = OcrLine { bbox: RectF { x: 30., y: 78., w: 380., h: 28. }, text: "PEACEFUL NIGHTS".into(), confidence: 1. };
    let p = paragraph_from_region(vec![l0, l1], &img).unwrap();
    assert_eq!(p.style.align, TextAlign::Right);
    assert!(preserved_gutter(&p).is_none());

    // Hero centered 2 lines where line 0 is wider than line 1 (must NOT trigger hanging_indent!).
    let h0 = OcrLine { bbox: RectF { x: 100., y: 20., w: 320., h: 32. }, text: "Build resilient software".into(), confidence: 1. };
    let h1 = OcrLine { bbox: RectF { x: 140., y: 60., w: 240., h: 32. }, text: "without friction".into(), confidence: 1. };
    let p2 = paragraph_from_region(vec![h0, h1], &img).unwrap();
    assert_eq!(p2.style.align, TextAlign::Center);
    assert!(p2.style.align_explicit_center);
    assert!(preserved_gutter(&p2).is_none());
}

#[test]
fn bullet_with_bracket_heading_keeps_preserved_gutter() {
    let mut img = white();
    let ink = Rgba([0, 0, 0, 255]);
    for y in 17..23 {
        for x in 14..20 { img[(x, y)] = ink; }
    }
    let mut ps = cluster_lines_to_paragraphs(
        vec![line(10., 10., 220., "• 【Portable Design】"), line(30., 35., 200., "Take it anywhere.")],
        &img,
    );
    assert_eq!(ps.len(), 1);
    ps[0].translated_text = "【便携可拆卸设计】随身携带。".into();
    assert_eq!(preserved_gutter(&ps[0]), Some(30.));
    let session = render_session(Arc::new(img.clone()), ps, &mut FontSystem::new(), &mut SwashCache::new());
    // Bullet stays untouched and translation starts at x=30 (no overlap!).
    assert_eq!(session.inpainted_image[(16, 19)], ink);
    assert_eq!(session.paragraphs[0].render_bbox.x, 30.);
}

#[test]
fn drop_cap_absorbs_without_space_and_keeps_body_height() {
    let img = RgbaImage::from_pixel(500, 200, Rgba([255; 4]));
    let lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 20., w: 42., h: 64. }, text: "T".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 70., y: 22., w: 320., h: 18. }, text: "ypography has evolved over".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 70., y: 46., w: 310., h: 18. }, text: "five centuries to guide readers".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 20., y: 70., w: 360., h: 18. }, text: "effortlessly through an article.".into(), confidence: 1. },
    ];
    let ps = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(ps.len(), 1, "drop-cap paragraph must stay merged as 1 paragraph");
    assert!(ps[0].source_text.starts_with("Typography "), "got: {}", ps[0].source_text);
    assert!(ps[0].style.drop_cap_rect.is_some());
    assert!(ps[0].style.orig_font_size < 20., "drop cap must not inflate body font size: {}", ps[0].style.orig_font_size);
    assert_eq!(ps[0].source_bbox.x, 20.);
}

#[test]
fn vertical_line_does_not_explode_font_size() {
    let img = RgbaImage::from_pixel(200, 400, Rgba([255; 4]));
    let v = OcrLine {
        bbox: RectF { x: 160., y: 20., w: 22., h: 320. },
        text: "伝統と革新が交差する".into(),
        confidence: 1.,
    };
    let ps = cluster_lines_to_paragraphs(vec![v], &img);
    assert_eq!(ps.len(), 1);
    assert!(ps[0].style.is_vertical);
    assert!(ps[0].style.orig_font_size < 25., "vertical font size exploded: {}", ps[0].style.orig_font_size);
}

#[test]
fn bokeh_photo_avoids_brown_gradient_stripe_and_black_ghost() {
    // Dark blurred photo with bright bokeh blobs & dark pillar intersecting the right sampling ring.
    let mut img = RgbaImage::from_fn(220, 120, |x, y| {
        let base = if x > 152 { 16 } else { 70 };
        let bokeh = (((y as f32 / 24.0).sin() * 22.0) + ((x as f32 / 19.0).cos() * 18.0)) as i32;
        let r = (base + bokeh).clamp(8, 250) as u8;
        let g = (base + bokeh / 2).clamp(8, 250) as u8;
        let b = (base / 2 + 12 + bokeh / 3).clamp(8, 250) as u8;
        Rgba([r, g, b, 255])
    });
    // Draw thick bright white text strokes in the center.
    for y in 44..62 {
        for x in 40..150 {
            if (x / 6) % 2 == 0 {
                img[(x, y)] = Rgba([250, 250, 250, 255]);
            }
        }
    }
    let mut ps = cluster_lines_to_paragraphs(
        vec![OcrLine { bbox: RectF { x: 36., y: 42., w: 120., h: 22. }, text: "without eye strain".into(), confidence: 1. }],
        &img,
    );
    let inpainted = analyze_and_inpaint(&img, &mut ps);
    assert!(ps[0].style.needs_stroke, "bokeh photo should classify as complex");
    // Ensure strokes did NOT get stamped dark black (lum < 20) from right-edge dark pillar.
    let inpainted_ref = &inpainted;
    let dark_ghost = (40..150u32)
        .flat_map(|x| (44..62u32).map(move |y| inpainted_ref[(x, y)].0))
        .filter(|c| c[0] < 20 && c[1] < 20 && c[2] < 20)
        .count();
    assert_eq!(dark_ghost, 0, "unexpected dark ghost pixels: {dark_ghost}");
}

#[test]
fn pink_purple_cta_keeps_white_foreground() {
    let pink = [220, 60, 145, 255];
    let white_fg = [255, 255, 255, 255];
    assert_eq!(ensure_wcag_contrast(white_fg, pink), white_fg);
}

#[test]
fn balanced_heading_wrap_avoids_orphan_char() {
    let img = RgbaImage::from_pixel(420, 160, Rgba([40, 35, 35, 255]));
    let mut ps = cluster_lines_to_paragraphs(
        vec![
            OcrLine { bbox: RectF { x: 80., y: 20., w: 300., h: 32. }, text: "DESIGNED FOR".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 20., y: 60., w: 360., h: 32. }, text: "PEACEFUL NIGHTS".into(), confidence: 1. },
        ],
        &img,
    );
    ps[0].style.is_heading = true;
    ps[0].translated_text = "专为宁静的夜晚而设计".into();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    let line_counts: std::collections::BTreeMap<usize, usize> = ps[0]
        .glyph_hitboxes
        .iter()
        .fold(std::collections::BTreeMap::new(), |mut m, h| {
            *m.entry(h.line_index).or_insert(0) += 1;
            m
        });
    if line_counts.len() == 2 {
        assert!(*line_counts.get(&1).unwrap_or(&0) >= 3, "heading orphan line: {line_counts:?}");
    }
    // Hitbox byte ranges must still map cleanly back to `translated_text` (no synthetic \n!).
    let full = slice_selected_text(
        &ps[0],
        &TextSelection {
            start_para_id: ps[0].id,
            start_char_idx: 0,
            end_para_id: ps[0].id,
            end_char_idx: ps[0].glyph_hitboxes.len() - 1,
        },
    );
    assert_eq!(full, Some("专为宁静的夜晚而设计"));
}

#[test]
fn latin_body_wrap_avoids_mid_word_break() {
    let img = white();
    let mut ps = cluster_lines_to_paragraphs(
        vec![
            OcrLine { bbox: RectF { x: 10., y: 10., w: 100., h: 20. }, text: "Platform".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 10., y: 34., w: 100., h: 20. }, text: "Name".into(), confidence: 1. },
        ],
        &img,
    );
    ps[0].translated_text = "Platform Package".into();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    // Collect text per visual line; "Platform" must stay on 1 line, not split "Platfor / m".
    let mut lines: std::collections::BTreeMap<usize, String> = std::collections::BTreeMap::new();
    for h in &ps[0].glyph_hitboxes {
        let s = &ps[0].translated_text[h.byte_range.clone()];
        lines.entry(h.line_index).or_default().push_str(s);
    }
    assert!(lines.values().any(|l| l.trim() == "Platform"), "word split across lines: {lines:?}");
}

#[test]
fn rtl_source_to_ltr_target_flips_alignment() {
    let img = RgbaImage::from_pixel(400, 120, Rgba([255; 4]));
    let mut ps = cluster_lines_to_paragraphs(
        vec![
            OcrLine { bbox: RectF { x: 120., y: 10., w: 260., h: 20. }, text: "الذكاء الاصطناعي في العمل".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 180., y: 36., w: 200., h: 20. }, text: "تقنية حديثة".into(), confidence: 1. },
        ],
        &img,
    );
    assert_eq!(ps[0].style.align, TextAlign::Right);
    ps[0].translated_text = "人工智能在实际应用中的表现非常出色".into();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    // Because target is LTR Chinese and source was RTL Arabic, glyphs should align LEFT (close to x=120).
    let min_x = ps[0].glyph_hitboxes.iter().map(|h| h.rect.x).fold(f32::INFINITY, f32::min);
    assert!((min_x - ps[0].render_bbox.x).abs() < 4.0, "expected left alignment after RTL->LTR flip, got min_x={min_x}, box_x={}", ps[0].render_bbox.x);
}

#[test]
fn doclayout_coherence_rejects_multi_bullet_and_size_jump() {
    let bullets = vec![
        line(10., 10., 200., "• First bullet"),
        line(10., 36., 200., "• Second bullet"),
    ];
    assert!(!is_region_structurally_coherent(&bullets));

    let mixed_size = vec![
        OcrLine { bbox: RectF { x: 10., y: 10., w: 200., h: 36. }, text: "Big Heading".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 10., y: 54., w: 200., h: 16. }, text: "small body text line".into(), confidence: 1. },
    ];
    assert!(!is_region_structurally_coherent(&mixed_size));

    let clean = vec![
        line(10., 10., 200., "normal sentence line one"),
        line(10., 34., 200., "continued cleanly here"),
    ];
    assert!(is_region_structurally_coherent(&clean));
}

#[test]
fn long_headings_and_long_bold_prefixes_are_not_truncated() {
    let img = RgbaImage::from_pixel(640, 240, Rgba([255; 4]));

    // 1. Very long Chinese explicit headings (>50 chars, 3 lines, no sentence period)
    let zh_heading_lines = vec![
        line(20., 20., 360., "一、面向超长跨语言文档截图识别场景的高"),
        line(20., 46., 360., "精度版面还原与自适应字号排版引擎设计"),
        line(20., 72., 340., "以及多核并行调度性能优化实践"),
    ];
    let zh_ps = cluster_lines_to_paragraphs(zh_heading_lines, &img);
    assert_eq!(zh_ps.len(), 1);
    assert!(zh_ps[0].source_text.chars().count() > 48);
    assert_eq!(zh_ps[0].source_lines.len(), 3);
    assert!(zh_ps[0].style.is_heading, "long 3-line CJK heading must be bold: {}", zh_ps[0].source_text);

    // 2. Very long English ALL-CAPS & Chapter headings (>80 chars, 10+ words, 3 lines)
    let en_allcaps = vec![
        line(20., 20., 360., "HIGH-THROUGHPUT MULTILINGUAL DOCUMENT"),
        line(20., 46., 360., "LAYOUT RECONSTRUCTION AND ADAPTIVE"),
        line(20., 72., 360., "TYPOGRAPHY FOR REAL-TIME SCREENSHOT TRANSLATION"),
    ];
    let en_ps = cluster_lines_to_paragraphs(en_allcaps, &img);
    assert_eq!(en_ps.len(), 1);
    assert!(en_ps[0].source_text.chars().count() > 80);
    assert!(en_ps[0].source_text.split_whitespace().count() >= 10);
    assert!(en_ps[0].style.is_heading, "long 3-line ALL-CAPS heading must be bold: {}", en_ps[0].source_text);

    // 3. Long bracketed heading without comma/period, long exclamatory/question headings
    for h in [
        "【核心架构升级】全面重构本地推理流水线并显著提升多语言超长小标题的识别与排版一致性体验",
        "【Very Long Product Architecture Highlight Label】 Built for High-Throughput Multilingual Document Translation Without Latency",
        "（二）关于在超长多栏网页截图中保持标题加粗层级一致并且消除孤字换行的系统性工程方案说明",
        "1.2.3 How to Architect Reliable High-Throughput OCR Pipelines With v1.4.0 and Node.js Support Without Losing Layout Precision?",
        "FINALLY HERE! A COMPLETE OVERHAUL OF OUR REAL-TIME MULTILINGUAL SCREENSHOT TRANSLATION ENGINE!",
    ] {
        assert!(is_explicit_heading_line(h), "expected long heading: {h}");
    }

    // 4. Long inline bracketed & colon bold prefixes (both source and translated)
    let long_zh_prefix = "【面向高并发场景的超长中文自定义标签与说明前缀标题】这里紧跟一段完整的正文内容，用于验证超长标签不会被长度上限截断。";
    assert!(has_strong_bold_prefix(long_zh_prefix));
    assert!(render::translated_bold_prefix_end(long_zh_prefix).is_some());

    let long_zh_colon = "面向跨平台多语言高并发截图识别场景的全新自适应排版与智能字号归一化引擎：这里是一段完整的中文正文说明。";
    assert!(has_strong_bold_prefix(long_zh_colon));
    assert!(render::translated_bold_prefix_end(long_zh_colon).is_some());

    let long_en_colon = "Ultra-Quiet Energy-Saving LED Night Light With Dusk to Dawn Sensor & Adjustable Warm Brightness: Provides gentle illumination throughout the entire night without disturbing sleep.";
    assert!(has_heading_prefix(long_en_colon));
    assert!(has_strong_bold_prefix(long_en_colon));
    assert!(render::translated_bold_prefix_end(long_en_colon).is_some());

    // French guillemet headings and long sentence-case descriptive colon prefixes
    assert!(is_explicit_heading_line("« Architecture de mise en page moderne : comment préserver la hiérarchie visuelle des sous-titres sur trois lignes ? »"));
    assert!(has_heading_prefix("Long descriptive configuration title for offline multi-language verification: When a colon prefix exceeds forty characters, the renderer should still keep it bold."));
    assert!(has_heading_prefix("Configuración avanzada para documentación técnica multilingüe: Cuando un título secundario supera los ochenta caracteres."));

    // 5. has_body_sentence_period guards vs abbreviations/versions/numbering
    for ok in [
        "1. Introduction to Distributed Systems",
        "1.2. Architecture Overview",
        "Release v1.4.0 With Node.js Performance Boost",
        "Dr. Smith Presents High-Speed OCR Tuning",
        "A. Executive Summary",
    ] {
        assert!(!has_body_sentence_period(ok), "should not be sentence period: {ok}");
    }
    for body in [
        "This is a normal long paragraph ending with a period.",
        "First sentence ends here. Second sentence has no trailing period",
        "这是一段带句号的普通长正文，用于验证不会被误判成整段加粗标题。",
        "第一句已经结束了。第二句哪怕没有句末句号也不该整段加粗",
        "普通长正文段落以分号结束；",
    ] {
        assert!(has_body_sentence_period(body), "expected sentence period guard: {body}");
        assert!(!is_explicit_heading_line(body), "body prose must not be heading: {body}");
    }

    // 6. False-positive guards: URLs, timestamps, lowercase sentences, plain multi-line body
    for non in [
        "https://example.com/very/long/path/that/must/never/be/bold",
        "12:30 meeting starts in conference room B with everyone",
        "this is a very long lowercase sentence with a colon: and it must never become bold",
        "When the user presses the save button in this application: the document is written to disk.",
        "这是一段普通的没有标题特征的多行正文内容，即便没有句号也绝不应该仅因为字数较多就被误判成整段加粗标题",
    ] {
        assert!(!is_explicit_heading_line(non), "should not be heading: {non}");
        assert!(!has_strong_bold_prefix(non), "should not be bold_prefix: {non}");
    }
}

#[test]
fn three_line_long_heading_renders_and_maps_selection_cleanly() {
    let img = RgbaImage::from_pixel(460, 220, Rgba([255; 4]));
    let mut ps = cluster_lines_to_paragraphs(
        vec![
            OcrLine { bbox: RectF { x: 20., y: 20., w: 380., h: 28. }, text: "一、面向超长跨语言文档截图识别".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 20., y: 54., w: 380., h: 28. }, text: "场景的高精度版面还原与自适应".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 20., y: 88., w: 380., h: 28. }, text: "字号排版引擎设计及实践总结".into(), confidence: 1. },
        ],
        &img,
    );
    assert_eq!(ps.len(), 1);
    assert!(ps[0].style.is_heading);
    let tr = "面向超长跨语言文档截图识别场景的高精度版面还原与自适应字号排版引擎设计以及多核并行调度性能优化实践总结";
    ps[0].translated_text = tr.into();

    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);

    let line_count = ps[0]
        .glyph_hitboxes
        .iter()
        .map(|h| h.line_index)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    assert!(line_count >= 2, "expected multi-line wrap for long heading, got {line_count}");

    let full = slice_selected_text(
        &ps[0],
        &TextSelection {
            start_para_id: ps[0].id,
            start_char_idx: 0,
            end_para_id: ps[0].id,
            end_char_idx: ps[0].glyph_hitboxes.len() - 1,
        },
    );
    assert_eq!(full, Some(tr));
}

#[test]
fn timestamp_quote_and_url_do_not_trigger_bold_prefix() {
    for bad in [
        "2026年12月30日12:30在测试环境完成全链路压测",
        "Meeting starts at 12:30 in room B today",
        "https://example.com/docs/layout",
        "「読みやすさ」とは、行間と余白の調和を指します。",
        "「核心概念」是指在分布式系统中保证一致性的机制。",
    ] {
        assert!(!has_strong_bold_prefix(bad), "should not be bold_prefix: {bad}");
        assert!(render::translated_bold_prefix_end(bad).is_none(), "translated_bold_prefix_end must reject: {bad}");
    }
    // Timestamp followed by a real heading colon still matches the real colon after `12:30`.
    let with_real = "2026年12月30日12:30 会议纪要：请所有研发成员准时参加评审。";
    assert!(has_strong_bold_prefix(with_real));
    let end = render::translated_bold_prefix_end(with_real).expect("should match second colon");
    assert!(with_real[..end].ends_with('：'));
}

#[test]
fn drop_cap_spacing_clamping_and_flags() {
    let img = RgbaImage::from_pixel(520, 260, Rgba([255; 4]));
    // Standalone Latin single-letter drop caps insert space.
    let mut a_lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 20., w: 36., h: 60. }, text: "A".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 64., y: 22., w: 300., h: 18. }, text: "new generation of desktop tools".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 64., y: 46., w: 290., h: 18. }, text: "arrived without heavy overhead.".into(), confidence: 1. },
    ];
    let _ = absorb_drop_caps(&mut a_lines);
    assert!(a_lines[0].text.starts_with("A new generation"), "got: {}", a_lines[0].text);

    let mut i_lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 20., w: 22., h: 60. }, text: "I".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 50., y: 22., w: 300., h: 18. }, text: "believe clear typography matters".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 50., y: 46., w: 290., h: 18. }, text: "for every single reader today.".into(), confidence: 1. },
    ];
    let _ = absorb_drop_caps(&mut i_lines);
    assert!(i_lines[0].text.starts_with("I believe clear"), "got: {}", i_lines[0].text);

    // Tall drop cap whose bottom extends past a following paragraph must be clamped.
    let split_lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 20., w: 40., h: 90. }, text: "W".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 68., y: 22., w: 320., h: 18. }, text: "hen paragraphs end early.".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 68., y: 46., w: 310., h: 18. }, text: "Next section begins cleanly.".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 20., y: 78., w: 360., h: 18. }, text: "Independent paragraph starts right here.".into(), confidence: 1. },
    ];
    let ps = cluster_lines_to_paragraphs(split_lines, &img);
    assert!(ps.len() >= 2);
    let dc_p = ps.iter().find(|p| p.style.drop_cap_rect.is_some()).expect("drop cap para");
    assert_eq!(dc_p.style.align, TextAlign::Left);
    assert!(!dc_p.style.align_explicit_center);
    assert!(!dc_p.style.keep_top);
    for other in &ps {
        if other.id == dc_p.id {
            continue;
        }
        assert!(
            dc_p.source_bbox.bottom() <= other.source_bbox.y + 0.01,
            "drop cap para overlapped next para: dc={:?}, other={:?}",
            dc_p.source_bbox,
            other.source_bbox
        );
    }
}

#[test]
fn sort_lines_reading_order_handles_transitive_overlap_cycle() {
    let mut lines = vec![
        OcrLine { bbox: RectF { x: 300., y: 10., w: 80., h: 20. }, text: "C".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 10., y: 19., w: 80., h: 20. }, text: "B".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 150., y: 28., w: 80., h: 20. }, text: "A".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 10., y: 70., w: 80., h: 20. }, text: "D".into(), confidence: 1. },
    ];
    sort_lines_reading_order(&mut lines);
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts.last(), Some(&"D"));
    assert_eq!(texts.len(), 4);
}

#[test]
fn indented_code_block_does_not_preserve_fake_bullet_gutter() {
    let mut img = white();
    // Draw full-height glyphs simulating `pub` in `[20..44, 10..26]`.
    for x in [22u32, 26, 30, 36, 40] {
        for y in 11..25 {
            img[(x, y)] = Rgba([20, 20, 20, 255]);
        }
    }
    let code_lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 10., w: 240., h: 16. }, text: "pub fn translate_target() {".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 44., y: 32., w: 160., h: 16. }, text: "match lang {".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 44., y: 54., w: 180., h: 16. }, text: "_ => unreachable!()".into(), confidence: 1. },
    ];
    let p = make_paragraph(0, code_lines, &img);
    assert!(!p.style.keep_top, "indented code must not set keep_top");
    assert!(preserved_gutter(&p).is_none(), "indented code must not preserve `pub` gutter");
    assert!(!has_preserved_hanging_bullet(&p));
}

#[test]
fn effective_height_has_no_cliff_at_155_pitch_ratio() {
    let img = RgbaImage::from_pixel(400, 140, Rgba([255; 4]));
    let mk = |pitch: f32| {
        make_paragraph(
            0,
            vec![
                OcrLine { bbox: RectF { x: 20., y: 10., w: 260., h: 20. }, text: "Line one sample text".into(), confidence: 1. },
                OcrLine { bbox: RectF { x: 20., y: 10. + pitch, w: 260., h: 20. }, text: "Line two sample text".into(), confidence: 1. },
            ],
            &img,
        )
        .style
        .orig_font_size
    };
    let s_310 = mk(31.0);
    let s_311 = mk(31.1);
    assert!(
        (s_310 - s_311).abs() < 0.25,
        "font size jumped at pitch 31.0 vs 31.1: {s_310} vs {s_311}"
    );
}

#[test]
fn join_lines_smart_handles_hyphens_apostrophes_and_punct() {
    let mk = |t: &str| OcrLine { bbox: RectF::default(), text: t.into(), confidence: 1. };
    assert_eq!(join_lines_smart(&[mk("inter-"), mk("national")]), "international");
    assert_eq!(join_lines_smart(&[mk("Self-"), mk("Hosted")]), "Self-Hosted");
    assert_eq!(join_lines_smart(&[mk("l’"), mk("économie")]), "l’économie");
    assert_eq!(join_lines_smart(&[mk("Hello"), mk(", world")]), "Hello, world");
    assert_eq!(join_lines_smart(&[mk("你好，"), mk("世界")]), "你好，世界");
    assert_eq!(join_lines_smart(&[mk("مرحبا"), mk("، بالعالم")]), "مرحبا، بالعالم");
}

#[test]
fn list_prefixes_and_two_row_column_gutter() {
    for marker in ["① 第一项", "・ 項目", "– dash item", "— emdash item", "✓ done"] {
        assert!(is_hard_list_prefix(marker), "expected hard list prefix: {marker}");
    }
    let two_row_two_col = vec![
        OcrLine { bbox: RectF { x: 10., y: 10., w: 120., h: 18. }, text: "Left col one".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 180., y: 10., w: 120., h: 18. }, text: "Right col one".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 10., y: 36., w: 120., h: 18. }, text: "Left col two".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 180., y: 36., w: 120., h: 18. }, text: "Right col two".into(), confidence: 1. },
    ];
    assert!(has_internal_column_gutter(&two_row_two_col));
}

#[test]
fn balanced_english_heading_maps_space_split_selection_exactly() {
    let img = RgbaImage::from_pixel(280, 140, Rgba([30, 30, 30, 255]));
    let mut ps = cluster_lines_to_paragraphs(
        vec![
            OcrLine { bbox: RectF { x: 20., y: 20., w: 220., h: 30. }, text: "HELLO WORLD".into(), confidence: 1. },
            OcrLine { bbox: RectF { x: 20., y: 56., w: 220., h: 30. }, text: "SYSTEM DESIGN".into(), confidence: 1. },
        ],
        &img,
    );
    let tr = "Hello World System Design";
    ps[0].style.is_heading = true;
    ps[0].translated_text = tr.into();
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    assert!(!ps[0].glyph_hitboxes.is_empty());
    let first_idx = 0;
    let last_idx = ps[0].glyph_hitboxes.len() - 1;
    let sel_last = slice_selected_text(
        &ps[0],
        &TextSelection {
            start_para_id: ps[0].id,
            start_char_idx: last_idx,
            end_para_id: ps[0].id,
            end_char_idx: last_idx,
        },
    );
    assert_eq!(sel_last, Some("n"), "last character byte offset drifted");
    let sel_first = slice_selected_text(
        &ps[0],
        &TextSelection {
            start_para_id: ps[0].id,
            start_char_idx: first_idx,
            end_para_id: ps[0].id,
            end_char_idx: first_idx,
        },
    );
    assert_eq!(sel_first, Some("H"));
    let full = slice_selected_text(
        &ps[0],
        &TextSelection {
            start_para_id: ps[0].id,
            start_char_idx: first_idx,
            end_para_id: ps[0].id,
            end_char_idx: last_idx,
        },
    );
    assert_eq!(full, Some(tr));
}

#[test]
fn small_caption_is_not_inflated_above_orig_font_size() {
    let img = RgbaImage::from_pixel(300, 80, Rgba([255; 4]));
    let mut ps = vec![ParagraphBlock {
        id: 0,
        source_bbox: RectF { x: 10., y: 10., w: 120., h: 12. },
        render_bbox: RectF { x: 10., y: 10., w: 120., h: 12. },
        source_lines: vec![OcrLine { bbox: RectF { x: 10., y: 10., w: 120., h: 12. }, text: "small caption text here".into(), confidence: 1. }],
        source_text: "small caption text here".into(),
        translated_text: "这是一段非常非常长的图注文字说明".into(),
        glyph_hitboxes: vec![],
        style: ParagraphStyle {
            orig_font_size: 8.5,
            ..Default::default()
        },
    }];
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    assert!(ps[0].style.fitted_font_size <= 10.5, "caption inflated to {}", ps[0].style.fitted_font_size);
}

#[test]
fn pill_buttons_with_border_gap_do_not_merge() {
    let mut img = RgbaImage::from_pixel(400, 80, Rgba([255; 4]));
    // Draw two separate dark bordered pills with white gap between them.
    for x in 10..110 {
        for y in 20..56 {
            img[(x, y)] = Rgba([220, 60, 145, 255]);
        }
    }
    for x in 126..226 {
        for y in 20..56 {
            img[(x, y)] = Rgba([30, 120, 220, 255]);
        }
    }
    let lines = vec![
        OcrLine { bbox: RectF { x: 20., y: 28., w: 80., h: 20. }, text: "Button A".into(), confidence: 1. },
        OcrLine { bbox: RectF { x: 136., y: 28., w: 80., h: 20. }, text: "Button B".into(), confidence: 1. },
    ];
    let ps = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(ps.len(), 2, "distinct bordered pills must not merge");
}

#[test]
fn xy_cut_sorts_three_column_paragraphs_with_banner() {
    let img = RgbaImage::from_pixel(900, 320, Rgba([255; 4]));
    let mk = |x: f32, y: f32, w: f32, h: f32, t: &str| OcrLine {
        bbox: RectF { x, y, w, h },
        text: t.into(),
        confidence: 1.,
    };
    // Feed banner + 3 columns (each with heading + body paragraph) out of order.
    let lines = vec![
        mk(20., 20., 840., 36., "GLOBAL THREE-COLUMN BANNER TITLE"),
        mk(320., 88., 220., 20., "Col 2 Heading"),
        mk(620., 88., 220., 20., "Col 3 Heading"),
        mk(20., 88., 220., 20., "Col 1 Heading"),
        mk(20., 140., 220., 16., "First paragraph in column one."),
        mk(320., 140., 220., 16., "First paragraph in column two."),
        mk(620., 140., 220., 16., "First paragraph in column three."),
        mk(20., 190., 220., 16., "Second paragraph in column one."),
        mk(320., 190., 220., 16., "Second paragraph in column two."),
        mk(620., 190., 220., 16., "Second paragraph in column three."),
    ];
    let ps = cluster_lines_to_paragraphs(lines, &img);
    let texts: Vec<&str> = ps.iter().map(|p| p.source_text.as_str()).collect();
    assert_eq!(
        texts,
        vec![
            "GLOBAL THREE-COLUMN BANNER TITLE",
            "Col 1 Heading",
            "First paragraph in column one.",
            "Second paragraph in column one.",
            "Col 2 Heading",
            "First paragraph in column two.",
            "Second paragraph in column two.",
            "Col 3 Heading",
            "First paragraph in column three.",
            "Second paragraph in column three.",
        ]
    );

    // Also verify a bottom footnote bridging col 1 + col 2 (not col 3) still keeps col 1 before col 2.
    let mut bridged = vec![
        mk(20., 20., 840., 36., "GLOBAL THREE-COLUMN BANNER TITLE"),
        mk(320., 88., 220., 20., "Col 2 Heading"),
        mk(620., 88., 220., 20., "Col 3 Heading"),
        mk(20., 88., 220., 20., "Col 1 Heading"),
        mk(20., 140., 220., 16., "First paragraph in column one."),
        mk(320., 140., 220., 16., "First paragraph in column two."),
        mk(620., 140., 220., 16., "First paragraph in column three."),
        mk(20., 200., 520., 16., "Footnote bridging columns one and two."),
    ];
    let ps2 = cluster_lines_to_paragraphs(std::mem::take(&mut bridged), &img);
    let texts2: Vec<&str> = ps2.iter().map(|p| p.source_text.as_str()).collect();
    assert_eq!(
        texts2,
        vec![
            "GLOBAL THREE-COLUMN BANNER TITLE",
            "Col 1 Heading",
            "First paragraph in column one.",
            "Col 2 Heading",
            "First paragraph in column two.",
            "Footnote bridging columns one and two.",
            "Col 3 Heading",
            "First paragraph in column three.",
        ]
    );
}

#[test]
fn single_line_headings_inherit_right_alignment_from_peer_body() {
    let img = RgbaImage::from_pixel(560, 340, Rgba([40, 30, 24, 255]));
    let mk_line = |x: f32, y: f32, w: f32, h: f32, t: &str| OcrLine {
        bbox: RectF { x, y, w, h },
        text: t.into(),
        confidence: 1.,
    };
    let mut p0 = paragraph_from_region(vec![mk_line(140., 58., 381., 38., "DESIGNED FOR")], &img).unwrap();
    p0.id = 0;
    p0.style.is_heading = true;
    p0.translated_text = "设计用于".into();

    let mut p1 = paragraph_from_region(vec![mk_line(54., 118., 465., 38., "PEACEFUL NIGHTS")], &img).unwrap();
    p1.id = 1;
    p1.style.is_heading = true;
    p1.translated_text = "宁静的夜晚".into();

    let mut p2 = paragraph_from_region(
        vec![
            mk_line(48., 177., 470., 22., "A soft, adjustable glow with 3 customisable"),
            mk_line(33., 208., 485., 22., "colour settings. Stepless dimming and touch"),
            mk_line(42., 238., 477., 22., "control for reading, feeds, and dark corners"),
            mk_line(313., 268., 205., 24., "without eye strain."),
        ],
        &img,
    )
    .unwrap();
    p2.id = 2;
    p2.translated_text = "具有3种可定制颜色设置的柔和可调发光。无级调光和触摸控制可用于阅读、夜奶和暗角，无需眼睛疲劳。".into();

    let mut ps = vec![p0, p1, p2];
    let mut fonts = FontSystem::new();
    let mut cache = SwashCache::new();
    layout_and_rasterize(&img, &mut ps, &mut fonts, &mut cache);
    assert_eq!(ps[0].style.align, TextAlign::Right);
    assert_eq!(ps[1].style.align, TextAlign::Right);
    assert_eq!(ps[2].style.align, TextAlign::Right);
    // Right edge of rendered heading glyphs must hug right edge ~520, not drift left.
    let p0_max_r = ps[0].glyph_hitboxes.iter().map(|h| h.rect.right()).fold(0.0_f32, f32::max);
    let p1_max_r = ps[1].glyph_hitboxes.iter().map(|h| h.rect.right()).fold(0.0_f32, f32::max);
    assert!(p0_max_r >= 505.0, "heading 0 drifted left: max_r={p0_max_r}");
    assert!(p1_max_r >= 505.0, "heading 1 drifted left: max_r={p1_max_r}");
}

#[test]
fn detects_and_erases_missed_drop_cap_in_notch() {
    let mut img = RgbaImage::from_pixel(820, 220, Rgba([255, 255, 255, 255]));
    // Draw a tall black drop cap 'A' inside the left notch [x=30..68, y=14..68] missed by DBNet.
    for y in 14..68u32 {
        for x in 32..66u32 {
            let diag_l = (x as i32 - (49 - (y - 14) as i32 * 16 / 54)).abs() <= 2;
            let diag_r = (x as i32 - (49 + (y - 14) as i32 * 16 / 54)).abs() <= 2;
            let bar = (y >= 46 && y <= 50) && x >= 38 && x <= 60;
            if diag_l || diag_r || bar {
                img[(x, y)] = Rgba([18, 18, 18, 255]);
            }
        }
    }
    let mk = |x: f32, y: f32, w: f32, h: f32, t: &str| OcrLine {
        bbox: RectF { x, y, w, h },
        text: t.into(),
        confidence: 0.99,
    };
    let lines = vec![
        mk(77., 13., 701., 22., "ROUND 8,000 METRES above the Mediterranean Sea"),
        mk(74., 45., 682., 26., "are gathered expectantly around a curious-looking"),
        mk(29., 81., 757., 24., "huge, translucent rose with copper-orange petals."),
        mk(28., 112., 692., 25., "in excitement. All of them are suddenly floating"),
        mk(30., 148., 737., 22., "meanwhile, has instantly unfurled into a flat sheet."),
        mk(28., 180., 523., 27., "array and has successfully deployed in zero gravity."),
    ];
    let mut ps = cluster_lines_to_paragraphs(lines, &img);
    assert_eq!(ps.len(), 1);
    let dc = ps[0].style.drop_cap_rect.expect("missed drop cap in left notch must be detected");
    assert!(dc.x <= 34.0 && dc.y <= 16.0 && dc.right() >= 64.0 && dc.bottom() >= 66.0, "unexpected dc rect: {dc:?}");
    let inpainted = analyze_and_inpaint(&img, &mut ps);
    // The tall black 'A' must be completely erased to white paper.
    for y in 14..68u32 {
        for x in 32..66u32 {
            let p = inpainted[(x, y)].0;
            assert!(p[0] >= 245 && p[1] >= 245 && p[2] >= 245, "residual ink at ({x},{y}): {p:?}");
        }
    }
}
