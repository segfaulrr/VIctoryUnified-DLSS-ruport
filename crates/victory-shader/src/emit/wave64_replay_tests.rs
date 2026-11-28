//! Replay a compute fixture with the production converter and read back every writable view.
//! Fixtures contain a local original shader, synthetic inputs and independent expected output.
use std::{fs, path::Path};

use super::{
    RootType,
    host::{Dispatch, Host, Root, Stride, View},
    lower,
};
use windows::Win32::Graphics::Direct3D12::{D3D12_FEATURE_D3D12_OPTIONS1, D3D12_FEATURE_DATA_D3D12_OPTIONS1};
use windows::Win32::Graphics::Dxgi::Common::*;

fn words(path: &Path) -> Vec<u32> {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (words, tail) = bytes.as_chunks::<4>();
    assert!(tail.is_empty());
    words.iter().map(|b| u32::from_le_bytes(*b)).collect()
}

struct Binding {
    index: usize,
    kind: String,
    stride: u32,
    dims: [u32; 3],
    data: Vec<u32>,
    texels: Vec<[f32; 4]>,
}

impl Binding {
    fn view(&self) -> View<'_> {
        let [width, height, depth] = self.dims;
        match self.kind.as_str() {
            "srv" => View::Buffer { data: &self.data, stride: Stride::Raw },
            "uav" => View::TypedUav { data: &self.data, format: DXGI_FORMAT_R32_TYPELESS, elem_bytes: 4 },
            "uint" => View::Buffer { data: &self.data, stride: Stride::Format(DXGI_FORMAT_R32_UINT, 4) },
            "float" => View::Buffer { data: &self.data, stride: Stride::Format(DXGI_FORMAT_R32_FLOAT, 4) },
            "cbv" => View::Cbv(&self.data),
            "tex" => View::Texture(width, height, &self.texels),
            "tex1" => View::Texture1D(width, &self.texels),
            "array" => View::TextureArray(width, height, depth, &self.texels),
            "tex3" => View::Texture3D(width, height, depth, &self.texels),
            "cube" => View::Cube(width, 1, &self.texels),
            "rwtex" | "rw3" => View::SeededTextureUav {
                width,
                height,
                volume_depth: (self.kind == "rw3").then_some(depth),
                data: &self.data,
            },
            "rwuint" => View::UintTextureUav(width, height),
            other => panic!("unsupported view kind {other}"),
        }
    }

    fn writable(&self) -> bool {
        self.kind == "uav" || self.kind.starts_with("rw")
    }
}

#[test]
#[ignore = "requires a private console shader and its compute fixture"]
fn replay_original_wave64_compute() {
    let folder = std::path::PathBuf::from(std::env::var_os("VICTORY_WAVE64_FIXTURE").expect("fixture"));
    let manifest = fs::read_to_string(folder.join("case.txt")).expect("manifest");
    let mut bindings = Vec::new();
    let mut constants = std::collections::BTreeMap::new();
    let mut groups = [1, 1, 1];
    let mut group_threads = 0;
    let mut tables = [16, 224];
    for line in manifest.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.is_empty() {
            continue;
        }
        let number = |i: usize| fields[i].parse::<u32>().expect("unsigned field");
        match fields[0] {
            "view" => {
                let index = number(1) as usize;
                let data = words(&folder.join(format!("view-{index}.bin")));
                let texels = if matches!(fields[2], "tex" | "tex1" | "tex3" | "array" | "cube") {
                    data.as_chunks::<4>().0.iter().map(|c| c.map(f32::from_bits)).collect()
                } else {
                    Vec::new()
                };
                bindings.push(Binding {
                    index,
                    kind: fields[2].into(),
                    stride: number(3),
                    dims: [number(4), number(5), number(6)],
                    data,
                    texels,
                });
            }
            "constant" => {
                constants.insert((number(1) as u8, number(2)), number(3));
            }
            "groups" => groups = [number(1), number(2), number(3)],
            "tables" => tables = [number(1), number(2)],
            "threads" => group_threads = number(1),
            _ => panic!("unknown manifest line {line}"),
        }
    }
    bindings.sort_by_key(|b| b.index);
    let count = bindings.last().expect("bindings").index + 1;
    let zero = [0; 64];
    let mut views: Vec<_> = (0..count).map(|_| View::Buffer { data: &zero, stride: Stride::Raw }).collect();
    let mut strides = vec![0; count];
    for b in &bindings {
        views[b.index] = b.view();
        strides[b.index] = b.stride;
    }
    let host = Host::new(false).expect("hardware");
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    unsafe {
        host.device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS1,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        ).expect("wave capabilities");
    }
    assert!(options.WaveOps.as_bool());
    assert_eq!(options.WaveLaneCountMax, 32, "a wave32-only adapter is required");
    let was = lower::TEST_HOST_WAVE.replace(Some(options.WaveLaneCountMax));
    let original = fs::read(folder.join("shader.bin")).expect("original console shader");
    let translate_at = std::time::Instant::now();
    let result = super::translate(&original);
    let translate_elapsed = translate_at.elapsed();
    lower::TEST_HOST_WAVE.set(was);
    let shader = result.expect("production converter");
    let mut ud = vec![0; shader.user_data_dwords().max(1) as usize];
    for u in &shader.user_data {
        ud[u.index as usize] = match u.root {
            RootType::Constants => constants.get(&(u.slot, u.dword)).copied().unwrap_or(0),
            RootType::Table => tables[u.slot as usize] * 32,
            RootType::Other(k) if k == super::USER_DISPATCH_THREADS_X => group_threads,
            other => panic!("missing fixture root {other:?} slot={} dword={}", u.slot, u.dword),
        };
    }
    assert!(shader.root_cbvs.is_empty() && shader.root_uavs.is_empty());
    let mut roots = vec![(0, Root::Constants(ud))];
    for (i, &reg) in shader.root_srvs.iter().enumerate() {
        assert!(reg == super::SLOT_STRIDES || reg == super::SLOT_TABLE_STRIDES, "missing SRV {reg}");
        roots.push((1 + i as u32, Root::View { srv: true, data: strides.clone() }));
    }
    let pipeline_at = std::time::Instant::now();
    let (root, pso) = host.compute_pipeline(&shader).expect("native pipeline");
    let dispatch = Dispatch {
        roots,
        views: &views,
        samplers: &[],
        groups,
    };
    let pipeline_elapsed = pipeline_at.elapsed();
    let dispatch_at = std::time::Instant::now();
    let out = host.dispatch(&root, &pso, &dispatch).expect("hardware readback");
    eprintln!(
        "translation={translate_elapsed:?} pipeline={pipeline_elapsed:?} dispatch_with_transfers={:?}",
        dispatch_at.elapsed(),
    );
    let writable: Vec<_> = bindings.iter().filter(|v| v.writable()).collect();
    assert_eq!(writable.len(), out.len());
    for (b, actual) in writable.into_iter().zip(out) {
        let dst = folder.join(format!("actual-{}.bin", b.index));
        fs::write(dst, actual.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>()).expect("save readback");
        let expected = folder.join(format!("want-{}.bin", b.index));
        if std::env::var_os("VICTORY_WAVE64_READBACK_ONLY").is_none() {
            let expect = words(&expected);
            assert_eq!(expect.len(), actual.len());
            if let Some(i) = expect.iter().zip(&actual).position(|(a, b)| a != b) {
                panic!("view {} at word {i}: expected {:#010x}, got {:#010x}", b.index, expect[i], actual[i]);
            }
        }
    }
}
