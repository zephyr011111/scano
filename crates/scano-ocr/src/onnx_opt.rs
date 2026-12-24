//! Lightweight zero-dependency ONNX protobuf rewriter for local OCR optimization.
//!
//! Appends GPU-native `ArgMax` + `ReduceMax` nodes to the tail of PaddleOCR's
//! `rec.onnx` graph so `[B, T, V]` (~140 MB FP32 logits) are reduced on-device
//! to compact `[B, T]` (`INT64` indices + `FLOAT` confidences, ~15 KB) before
//! PCIe readback.

use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

pub const CTC_INDICES_OUTPUT: &str = "scano_ctc_indices";
pub const CTC_MAXIMA_OUTPUT: &str = "scano_ctc_maxima";
const CACHE_NAME: &str = "rec.argmax.v2.onnx";
const CACHE_META: &str = "rec.argmax.v2.meta";

// Protobuf wire types.
const WIRE_VARINT: u64 = 0;
const WIRE_I64: u64 = 1;
const WIRE_LEN: u64 = 2;
const WIRE_I32: u64 = 5;

// ONNX TensorProto.DataType constants.
const ONNX_FLOAT: u64 = 1;
const ONNX_INT64: u64 = 7;

// ONNX AttributeProto.AttributeType constants.
const ATTR_INT: u64 = 2;
const ATTR_INTS: u64 = 7;

fn read_varint(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        let &b = buf.get(*pos).ok_or_else(|| "truncated varint".to_string())?;
        *pos += 1;
        if shift >= 64 {
            return Err("varint overflow".into());
        }
        val |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok(val);
        }
        shift += 7;
    }
}

fn write_varint(out: &mut Vec<u8>, mut val: u64) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        if val == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn write_tag(out: &mut Vec<u8>, field_num: u64, wire_type: u64) {
    write_varint(out, (field_num << 3) | wire_type);
}

fn write_bytes_field(out: &mut Vec<u8>, field_num: u64, bytes: &[u8]) {
    write_tag(out, field_num, WIRE_LEN);
    write_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

fn write_string_field(out: &mut Vec<u8>, field_num: u64, s: &str) {
    write_bytes_field(out, field_num, s.as_bytes());
}

fn write_varint_field(out: &mut Vec<u8>, field_num: u64, val: u64) {
    write_tag(out, field_num, WIRE_VARINT);
    write_varint(out, val);
}

/// Iterates raw protobuf fields, yielding `(field_num, wire_type, raw_field_slice, payload_slice)`.
fn scan_fields<'a>(buf: &'a [u8]) -> Result<Vec<(u64, u64, &'a [u8], &'a [u8])>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < buf.len() {
        let start = pos;
        let tag = read_varint(buf, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 7;
        let payload = match wire_type {
            WIRE_VARINT => {
                let v_start = pos;
                let _ = read_varint(buf, &mut pos)?;
                &buf[v_start..pos]
            }
            WIRE_I64 => {
                let end = pos.checked_add(8).ok_or("i64 overflow")?;
                if end > buf.len() {
                    return Err("truncated i64".into());
                }
                let s = &buf[pos..end];
                pos = end;
                s
            }
            WIRE_LEN => {
                let len = read_varint(buf, &mut pos)? as usize;
                let end = pos.checked_add(len).ok_or("len overflow")?;
                if end > buf.len() {
                    return Err("truncated length-delimited field".into());
                }
                let s = &buf[pos..end];
                pos = end;
                s
            }
            WIRE_I32 => {
                let end = pos.checked_add(4).ok_or("i32 overflow")?;
                if end > buf.len() {
                    return Err("truncated i32".into());
                }
                let s = &buf[pos..end];
                pos = end;
                s
            }
            other => return Err(format!("unsupported protobuf wire type {other}")),
        };
        out.push((field_num, wire_type, &buf[start..pos], payload));
    }
    Ok(out)
}

fn extract_first_string_field(msg: &[u8], target_field: u64) -> Option<String> {
    let fields = scan_fields(msg).ok()?;
    for (fn_num, wt, _, payload) in fields {
        if fn_num == target_field && wt == WIRE_LEN {
            return std::str::from_utf8(payload).ok().map(str::to_owned);
        }
    }
    None
}

fn extract_default_opset(model_fields: &[(u64, u64, &[u8], &[u8])]) -> u64 {
    for &(fn_num, wt, _, payload) in model_fields {
        if fn_num != 8 || wt != WIRE_LEN {
            continue;
        }
        let Ok(op_fields) = scan_fields(payload) else {
            continue;
        };
        let mut domain = "";
        let mut version = 0u64;
        for (f2, w2, _, p2) in op_fields {
            if f2 == 1 && w2 == WIRE_LEN {
                domain = std::str::from_utf8(p2).unwrap_or("");
            } else if f2 == 2 && w2 == WIRE_VARINT {
                let mut idx = 0;
                if let Ok(v) = read_varint(p2, &mut idx) {
                    version = v;
                }
            }
        }
        if domain.is_empty() || domain == "ai.onnx" {
            return version;
        }
    }
    11
}

fn encode_attr_int(name: &str, value: i64) -> Vec<u8> {
    let mut buf = Vec::with_capacity(32);
    write_string_field(&mut buf, 1, name);
    write_varint_field(&mut buf, 3, value as u64);
    write_varint_field(&mut buf, 20, ATTR_INT);
    buf
}

fn encode_attr_ints(name: &str, values: &[i64]) -> Vec<u8> {
    // AttributeProto.ints is field 8 (field 7 is floats).
    let mut buf = Vec::with_capacity(32);
    write_string_field(&mut buf, 1, name);
    for &v in values {
        write_varint_field(&mut buf, 8, v as u64);
    }
    write_varint_field(&mut buf, 20, ATTR_INTS);
    buf
}

fn encode_node(
    inputs: &[&str],
    outputs: &[&str],
    name: &str,
    op_type: &str,
    attrs: &[Vec<u8>],
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(128);
    for &inp in inputs {
        write_string_field(&mut buf, 1, inp);
    }
    for &out in outputs {
        write_string_field(&mut buf, 2, out);
    }
    write_string_field(&mut buf, 3, name);
    write_string_field(&mut buf, 4, op_type);
    for attr in attrs {
        write_bytes_field(&mut buf, 5, attr);
    }
    buf
}

fn encode_i64_1d_initializer(name: &str, values: &[i64]) -> Vec<u8> {
    // TensorProto:
    //   field 1: repeated int64 dims
    //   field 2: int32 data_type (7 = INT64)
    //   field 7: repeated int64 int64_data
    //   field 8: string name
    let mut buf = Vec::with_capacity(64);
    write_varint_field(&mut buf, 1, values.len() as u64);
    write_varint_field(&mut buf, 2, ONNX_INT64);
    for &v in values {
        write_varint_field(&mut buf, 7, v as u64);
    }
    write_string_field(&mut buf, 8, name);
    buf
}

fn encode_value_info_2d(name: &str, elem_type: u64) -> Vec<u8> {
    // TensorShapeProto.Dimension { dim_param: "batch" / "time" } (field 2)
    let mut dim_b = Vec::new();
    write_string_field(&mut dim_b, 2, "batch");
    let mut dim_t = Vec::new();
    write_string_field(&mut dim_t, 2, "time");

    let mut shape = Vec::new();
    write_bytes_field(&mut shape, 1, &dim_b);
    write_bytes_field(&mut shape, 1, &dim_t);

    let mut tensor_type = Vec::new();
    write_varint_field(&mut tensor_type, 1, elem_type);
    write_bytes_field(&mut tensor_type, 2, &shape);

    let mut type_proto = Vec::new();
    write_bytes_field(&mut type_proto, 1, &tensor_type);

    let mut vi = Vec::new();
    write_string_field(&mut vi, 1, name);
    write_bytes_field(&mut vi, 2, &type_proto);
    vi
}

/// Appends GPU-executable `ArgMax(axis=2, keepdims=0)` and `ReduceMax(axis=2, keepdims=0)`
/// to the end of a `[B, T, V]` CTC recognition ONNX model, replacing its output with
/// `(scano_ctc_indices: INT64[B, T], scano_ctc_maxima: FLOAT[B, T])`.
pub fn patch_rec_onnx_with_gpu_argmax(src: &[u8]) -> Result<Vec<u8>, String> {
    let model_fields = scan_fields(src)?;
    let opset = extract_default_opset(&model_fields);

    let mut out_model = Vec::with_capacity(src.len() + 512);
    let mut patched_graph = false;

    for &(fn_num, wt, raw, payload) in &model_fields {
        if fn_num != 7 || wt != WIRE_LEN {
            out_model.extend_from_slice(raw);
            continue;
        }
        let graph_fields = scan_fields(payload)?;
        let mut orig_outputs = Vec::new();
        for &(g_fn, g_wt, _, g_payload) in &graph_fields {
            if g_fn == 12 && g_wt == WIRE_LEN {
                if let Some(name) = extract_first_string_field(g_payload, 1) {
                    orig_outputs.push(name);
                }
            }
        }
        if orig_outputs.len() != 1 {
            return Err(format!(
                "expected single recognition output, found {}",
                orig_outputs.len()
            ));
        }
        let logits_name = orig_outputs[0].as_str();

        let argmax_node = encode_node(
            &[logits_name],
            &[CTC_INDICES_OUTPUT],
            "scano_ctc_argmax",
            "ArgMax",
            &[encode_attr_int("axis", 2), encode_attr_int("keepdims", 0)],
        );

        let (reducemax_node, axes_init) = if opset >= 18 {
            const AXES_NAME: &str = "scano_ctc_axes_2";
            (
                encode_node(
                    &[logits_name, AXES_NAME],
                    &[CTC_MAXIMA_OUTPUT],
                    "scano_ctc_reducemax",
                    "ReduceMax",
                    &[encode_attr_int("keepdims", 0)],
                ),
                Some(encode_i64_1d_initializer(AXES_NAME, &[2])),
            )
        } else {
            (
                encode_node(
                    &[logits_name],
                    &[CTC_MAXIMA_OUTPUT],
                    "scano_ctc_reducemax",
                    "ReduceMax",
                    &[encode_attr_ints("axes", &[2]), encode_attr_int("keepdims", 0)],
                ),
                None,
            )
        };

        let vi_indices = encode_value_info_2d(CTC_INDICES_OUTPUT, ONNX_INT64);
        let vi_maxima = encode_value_info_2d(CTC_MAXIMA_OUTPUT, ONNX_FLOAT);

        let mut new_graph = Vec::with_capacity(payload.len() + 512);
        for &(g_fn, g_wt, g_raw, _) in &graph_fields {
            // Strip original graph.output (field 12); preserve everything else verbatim.
            if g_fn == 12 && g_wt == WIRE_LEN {
                continue;
            }
            new_graph.extend_from_slice(g_raw);
        }
        if let Some(init) = axes_init {
            write_bytes_field(&mut new_graph, 5, &init);
        }
        write_bytes_field(&mut new_graph, 1, &argmax_node);
        write_bytes_field(&mut new_graph, 1, &reducemax_node);
        write_bytes_field(&mut new_graph, 12, &vi_indices);
        write_bytes_field(&mut new_graph, 12, &vi_maxima);

        write_bytes_field(&mut out_model, 7, &new_graph);
        patched_graph = true;
    }

    if !patched_graph {
        return Err("ONNX model missing GraphProto".into());
    }
    Ok(out_model)
}

fn source_fingerprint(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("{}:{mtime}", meta.len()))
}

/// Ensures a cached GPU-ArgMax patched copy of `rec.onnx` exists alongside the
/// source model. Rebuilds automatically if `rec.onnx` changes.
pub fn ensure_rec_argmax_model(dir: &Path) -> Option<PathBuf> {
    let src_path = dir.join("rec.onnx");
    let fp = source_fingerprint(&src_path)?;
    let dst_path = dir.join(CACHE_NAME);
    let meta_path = dir.join(CACHE_META);

    if dst_path.is_file()
        && fs::read_to_string(&meta_path)
            .ok()
            .is_some_and(|s| s.trim() == fp)
    {
        return Some(dst_path);
    }

    let raw = fs::read(&src_path).ok()?;
    let patched = match patch_rec_onnx_with_gpu_argmax(&raw) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("[scano-ocr] rec.onnx GPU-ArgMax patch skipped: {e}");
            return None;
        }
    };
    let tmp = dir.join(format!("{CACHE_NAME}.tmp"));
    if fs::write(&tmp, &patched).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    if fs::rename(&tmp, &dst_path).is_err() {
        let _ = fs::remove_file(&tmp);
        return None;
    }
    let _ = fs::write(&meta_path, fp);
    Some(dst_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_rec_model(opset: u64) -> Vec<u8> {
        let mut graph = Vec::new();
        let vi_in = encode_value_info_2d("x", ONNX_FLOAT);
        let vi_out = encode_value_info_2d("fetch_name_0", ONNX_FLOAT);
        write_bytes_field(&mut graph, 11, &vi_in);
        write_bytes_field(&mut graph, 12, &vi_out);

        let mut opset_proto = Vec::new();
        write_string_field(&mut opset_proto, 1, "");
        write_varint_field(&mut opset_proto, 2, opset);

        let mut model = Vec::new();
        write_varint_field(&mut model, 1, 6);
        write_bytes_field(&mut model, 7, &graph);
        write_bytes_field(&mut model, 8, &opset_proto);
        model
    }

    #[test]
    fn patches_opset11_and_opset18_cleanly() {
        for opset in [11u64, 18u64] {
            let src = fake_rec_model(opset);
            let patched = patch_rec_onnx_with_gpu_argmax(&src).expect("patch ok");
            let fields = scan_fields(&patched).expect("valid model protobuf");
            let (_, _, _, graph) = fields
                .iter()
                .find(|f| f.0 == 7)
                .copied()
                .expect("has graph");
            let g_fields = scan_fields(graph).expect("valid graph protobuf");
            let outputs: Vec<String> = g_fields
                .iter()
                .filter(|f| f.0 == 12)
                .filter_map(|f| extract_first_string_field(f.3, 1))
                .collect();
            assert_eq!(outputs, vec![CTC_INDICES_OUTPUT, CTC_MAXIMA_OUTPUT]);
            let node_count = g_fields.iter().filter(|f| f.0 == 1).count();
            assert_eq!(node_count, 2);
            let init_count = g_fields.iter().filter(|f| f.0 == 5).count();
            assert_eq!(init_count, usize::from(opset >= 18));
        }
    }
}
