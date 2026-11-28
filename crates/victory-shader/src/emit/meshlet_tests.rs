//! Runs the unmodified console triangle collector on a hardware wave32 device.
//! The console container is supplied locally. All geometry and descriptors are synthetic.
use super::host::{Dispatch, Host, Root, Stride, View};
use super::{HostShader, lower};
use crate::native::RootType;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32A32_FLOAT,
};

const SCENE: usize = 16;
const WORK: usize = 136;
const ALLOC_BYTES: u32 = 32768;
const GUARD: u32 = 0x7f7f_1234;

#[derive(Clone, Copy, Debug)]
enum Selection {
    All,
    Boundary,
    Empty,
}

fn run_case(host: &Host, shader: &HostShader, count: usize, selection: Selection, meshlets: bool) {
    let (root, pso) = host.compute_pipeline(shader).expect("real compute PSO");
    let zero = [0; 64];
    let mut query = [0; 24];
    query[10] = 1.0f32.to_bits(); // facing direction
    query[19] = 10.0f32.to_bits(); // search sphere radius
    let mut work = [0; 13];
    work[0] = count as u32;
    work[2] = 1; // heap index of position stream
    work[3] = 12; // XYZ float stride
    // Optional per-vertex exclusion flag: stride 4 at byte 2048 of the vertex buffer.
    work[4] = (2048 << 8) | 4;
    work[6] = u32::MAX;
    work[9] = if matches!(selection, Selection::All) { 0 } else { 2 };
    work[10] = u32::MAX; // no instance transform
    work[12] = u32::MAX;
    let settings = [2, 4, (-1.0f32).to_bits()];
    let mut allocator = [0; 64];
    allocator[7] = ALLOC_BYTES;
    allocator[10] = 1;
    let mut pool = vec![0; ALLOC_BYTES as usize / 4 + 1];
    pool[ALLOC_BYTES as usize / 4] = ALLOC_BYTES - 16;
    let mut vertices = vec![0; 512 + 129];
    for i in 0..128 {
        let mut pos = match i {
            0..32 => [0.0f32, 0.0, 0.0],
            32..64 => [1.0, 0.0, 0.0],
            _ => [0.0, 1.0, 0.0],
        };
        if i >= 120 {
            vertices[512 + i + 1] = 0xff00_0000;
            pos = match i {
                120 => [1000.0, 0.0, 0.0],
                121 => [1001.0, 0.0, 0.0],
                _ => [1000.0, 1.0, 0.0],
            };
        }
        vertices[(i + 1) * 3..(i + 2) * 3].copy_from_slice(&pos.map(f32::to_bits));
    }
    let start = 67;
    let table = start + count + 16;
    let mut mesh = vec![0; table + 64];
    mesh[0] = 16; // triangle words start at byte (16 << 4) + 12
    mesh[1] = (table - start) as u32;
    let mut indices = vec![0; (count * 3).max(4)];
    let mut expected = Vec::new();
    for i in 0..count {
        let keep = match selection {
            Selection::All => true,
            Selection::Empty => false,
            Selection::Boundary => i + 1 == count
                || matches!(i % 1024, 0 | 31 | 32 | 63 | 64 | 127 | 511 | 512 | 1023),
        };
        let ids = if keep {
            [i as u32 % 32, 32 + (i as u32 / 32) % 32, 64 + (i as u32 / 1024) % 32]
        } else {
            [120, 121, 122]
        };
        let triangle = ids.map(|v| v + 1);
        indices[i * 3..i * 3 + 3].copy_from_slice(&triangle);
        mesh[start + i] = ids[0] | ids[1] << 7 | ids[2] << 14;
        if keep {
            expected.push(triangle);
        }
    }
    for i in 0..64 {
        mesh[table + i] = (2 * i + 1) as u32 | ((2 * i + 2) as u32) << 16;
    }
    let raw = |data| View::Buffer { data, stride: Stride::Raw };
    let output = vec![GUARD; 4 * (4 * count + 32)];
    let mut views: Vec<_> = (0..WORK + 9).map(|_| raw(&zero)).collect();
    views[0] = if meshlets {
        raw(&mesh)
    } else {
        View::Buffer { data: &indices, stride: Stride::Format(DXGI_FORMAT_R32_UINT, 4) }
    };
    views[1] = raw(&vertices);
    views[WORK] = raw(&query);
    views[WORK + 1] = raw(&work);
    views[WORK + 2] = raw(&settings);
    views[WORK + 3] = View::TypedUav { data: &pool, format: DXGI_FORMAT_R32_TYPELESS, elem_bytes: 4 };
    views[WORK + 4] = View::RawUav(32);
    views[WORK + 5] = View::RawUav(32);
    views[WORK + 6] = View::TypedUav { data: &output, format: DXGI_FORMAT_R32G32B32A32_FLOAT, elem_bytes: 16 };
    views[WORK + 7] = View::RawUav(32);
    views[WORK + 8] = View::Cbv(&allocator);
    let mut ud = vec![0; shader.user_data_dwords() as usize];
    for u in &shader.user_data {
        if u.root == RootType::Table {
            ud[u.index as usize] = 32 * (if u.slot == 0 { SCENE } else { WORK }) as u32;
        }
    }
    assert!(shader.root_cbvs.is_empty() && shader.root_uavs.is_empty());
    assert_eq!(shader.root_srvs, [super::SLOT_STRIDES]);
    let mut strides = vec![1; views.len()];
    if !meshlets {
        strides[0] = super::VIEW_INTEGER | 4;
    }
    let roots = vec![(0, Root::Constants(ud)), (1, Root::View { srv: true, data: strides })];
    let dispatch = Dispatch { roots, views: &views, samplers: &[], groups: [1, 1, 1] };
    let out = host.dispatch(&root, &pso, &dispatch).expect("hardware dispatch/readback");
    let args = &out[4][..5];
    eprintln!("meshlets={meshlets} input={count} selection={selection:?} expected={} indirect={args:?}", expected.len());
    assert_eq!(args[0] as usize, expected.len() * 3, "indirect vertex count");
    assert_eq!((args[1], args[3], args[4]), (1, 0, 0));
    let stream = &out[3];
    if expected.is_empty() {
        assert!(stream.iter().all(|&w| w == GUARD));
        return;
    }
    assert_eq!(args[2], 8, "nonzero first vertex from the allocator");
    let begin = args[2] as usize * 4;
    let end = begin + expected.len() * 12;
    assert!(stream[..begin].iter().chain(&stream[end..]).all(|&w| w == GUARD), "out-of-range write");
    let mut got: Vec<[u32; 3]> = stream[begin..end].chunks_exact(12).map(|t| {
        assert!(t.chunks_exact(4).all(|v| v.iter().all(|&w| w == v[0])));
        [t[0], t[4], t[8]]
    }).collect();
    got.sort_unstable();
    expected.sort_unstable();
    assert_eq!(got, expected, "triangle records");
}

#[test]
#[ignore = "requires the original collector container and a hardware wave32 device"]
fn collector_writes_every_selected_triangle() {
    let host = Host::new(false).expect("SM 6.6 hardware");
    for (env, meshlets) in [("VICTORY_TEST_COLLECTOR", true), ("VICTORY_TEST_LINEAR_COLLECTOR", false)] {
        let bytes = std::fs::read(std::env::var_os(env).expect(env)).expect("original container");
        let was = lower::TEST_HOST_WAVE.replace(Some(32));
        let shader = super::translate(&bytes).expect("production converter");
        lower::TEST_HOST_WAVE.set(was);
        for count in [0, 1, 31, 32, 33, 64, 65, 1024, 2049] {
            run_case(&host, &shader, count, Selection::All, meshlets);
        }
        for selection in [Selection::Boundary, Selection::Empty] {
            run_case(&host, &shader, 2049, selection, meshlets);
        }
        // The final bit of the last guest bitset dword is a live triangle.
        run_case(&host, &shader, 8183 * 32, Selection::Boundary, meshlets);
    }
}
