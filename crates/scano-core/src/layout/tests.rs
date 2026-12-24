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
    assert!((top - r.y).abs() < 0.01);
}

#[test]
fn five_bullet_list_items_stay_separate_left_aligned_and_normalized() {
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
    let first_size = blocks[0].style.fitted_font_size;
    for p in &blocks {
        assert!((p.style.fitted_font_size - first_size).abs() < 0.01);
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
