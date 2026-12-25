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
    assert_eq!(p.style.source_line_pitch, 26.);
    for n in 1..=2 {
        let p = paragraph_from_region(p.source_lines[..n].to_vec(), &img).unwrap();
        assert_eq!(p.style.source_line_pitch, 0.);
    }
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
