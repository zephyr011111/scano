use super::*;
use image::Rgba;

fn line(x:f32,y:f32,w:f32,text:&str) -> OcrLine {
    OcrLine { bbox:RectF { x,y,w,h:20. }, text:text.into(), confidence:1. }
}

fn white() -> RgbaImage { RgbaImage::from_pixel(320,120,Rgba([255;4])) }

#[test]
fn reading_order_and_alignment() {
    for (x,w,align) in [(10.,100.,TextAlign::Left),(20.,80.,TextAlign::Center),
        (30.,80.,TextAlign::Right),(50.,80.,TextAlign::Left)] {
        let p = cluster_lines_to_paragraphs(vec![line(10.,35.,100.,"second"),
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
        line(10.,34.,100.,"• item"),line(10.,34.,100.,"[X] done")] {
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
    let s=TextSelection { para_id:p.id,start_char_idx:5,end_char_idx:3 };
    assert_eq!(slice_selected_text(p,&s),Some("é\nRu"));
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
    let bottom = p.glyph_hitboxes.last().unwrap().rect.bottom();
    assert!(((top-r.y)-(r.bottom()-bottom)).abs() < 0.01);
}
