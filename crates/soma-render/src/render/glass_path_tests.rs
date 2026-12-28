mod gpu {
    use crate::math::{Affine3, cross, dot, scaled, unit};
    use crate::node::NodeLibrary;
    use crate::render::albedo::reference::Lobe;
    use crate::render::glass_tests::{GLASS, cauchy_index, refracted};
    use crate::render::lobe_tests::{LAMBERT, Surface};
    use crate::render::material::grey;
    use crate::render::path::Techniques;
    use crate::render::spectrum::reference;
    use crate::render::testing::{at, camera, context, cube, sky_image, spectral};
    use crate::render::world::{
        LAMP, Options, Paint, RGB, WHITE, World, assert_mean, assert_same_light, dome, light,
        mean_and_error, paint, sky, square, upsampling_error,
    };
    use crate::render::{ColorMode, Render, RenderTarget, View, Warning};
    use crate::scene::{Camera, LightShape, Mesh};

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the points of a mesh are in single precision"
    )]
    fn outward_box(size: f64) -> Mesh {
        cube(|[x, y, z]| {
            let [x, y, z] = [-x, y, z].map(|value| value * size);
            [
                0.8 * x + 0.36 * y + 0.48 * z,
                0.7 * y - 0.6 * z + 0.2 * x,
                -0.6 * x + 0.48 * y + 0.64 * z,
            ]
            .map(|value| value as f32)
        })
    }

    fn narrow(aperture: f32) -> Camera {
        Camera {
            aperture: [aperture; 2],
            ..camera()
        }
    }

    fn colors() -> [ColorMode; 2] {
        [ColorMode::Rgb, spectral(4)]
    }

    #[test]
    fn gpu_closed_clear_glass_disappears_in_a_uniform_sky() {
        const INTERPOLATION_ERROR: f64 = 5.0e-3;

        let context = context();
        let with = |ior, roughness, dispersion, transmission, weight| Surface {
            weight,
            roughness,
            ior,
            transmission,
            dispersion,
            ..GLASS
        };
        let at_the_limit = with(1.0035, 0.1, 2.0, 1.0, 1.0);
        let smallest = 1.0 + 2.0_f64.powi(-15) / at_the_limit.lobe().width();
        assert!(f64::from(at_the_limit.ior) > smallest);
        assert!(cauchy_index(1.0035, 2.0, 700.0) < smallest);
        for (name, surface) in [
            ("smooth", with(1.02, 0.0, 0.05, 1.0, 1.0)),
            ("polished", with(1.5, 0.0, 0.0, 1.0, 1.0)),
            ("rough", with(1.5, 0.5, 0.0, 1.0, 1.0)),
            ("very rough", with(1.33, 1.0, 0.0, 1.0, 1.0)),
            ("dispersive", with(1.6, 0.1, 0.05, 1.0, 1.0)),
            ("strongly dispersive", with(1.04, 0.1, 1.0, 1.0, 1.0)),
            ("dispersive at the limit", at_the_limit),
            ("partly opaque", with(1.5, 0.3, 0.05, 0.6, 1.0)),
            ("smooth and partly opaque", with(1.02, 0.0, 0.05, 0.6, 1.0)),
            ("reflecting", with(1.5, 0.3, 0.05, 1.0, 30.0)),
        ] {
            let world = World::new(
                [(outward_box(1.0), at([0.0, 0.0, -3.0]), paint(surface))],
                [sky(1.0)],
                narrow(0.1),
            );
            for color in colors() {
                let options = Options {
                    color,
                    max_depth: 100,
                    samples: 4,
                    ..RGB
                };
                let pixels = world.trace(&context, options);
                let name = format!("{name}, {color}");
                let tolerance = INTERPOLATION_ERROR + upsampling_error(color);
                assert_mean(&name, &pixels, [1.0; 3], tolerance);
            }
        }
    }

    fn turned([sine, cosine]: [f64; 2], translation: [f64; 3]) -> Affine3 {
        let z_axis = [sine, 0.0, cosine];
        let y_axis = [0.0, 1.0, 0.0];
        Affine3 {
            x_axis: cross(y_axis, z_axis),
            y_axis,
            z_axis,
            translation,
        }
    }

    #[test]
    fn gpu_slab_absorbs_along_the_refracted_path_or_tints_at_its_faces() {
        const THICKNESS: f64 = 0.5;
        const LENGTH: f64 = 0.4;
        const TOLERANCE: f64 = 1.0e-3;

        let context = context();
        let (sine, cosine) = 0.6_f64.sin_cos();
        let normal = [sine, 0.0, cosine];
        let inside = refracted([0.0, 0.0, 1.0], normal, 1.5).unwrap();
        let across = -dot(inside, normal);
        let reflected = Lobe::new(0.0, 1.5).fresnel(cosine);
        for (color, passed) in [
            (ColorMode::Rgb, [0.3_f32, 0.8, 0.6]),
            (ColorMode::Rgb, [0.0, 1.0, 0.5]),
            (spectral(4), [0.5; 3]),
        ] {
            for (metres_per_unit, depth) in
                [(1.0, 40.0), (0.01, 0.4), (1000.0, 40_000.0), (1.0, 0.0)]
            {
                let glass = Surface {
                    roughness: 0.0,
                    passed,
                    depth,
                    ..GLASS
                };
                let front = [0.0, 0.0, -4.0];
                let back = [0, 1, 2].map(|axis| front[axis] - THICKNESS * normal[axis]);
                let faces = [
                    (turned([sine, cosine], front), paint(glass)),
                    (turned([-sine, -cosine], back), paint(glass)),
                ];
                let world = World::in_units(
                    metres_per_unit,
                    faces.map(|(matrix, paint)| (square(50.0), matrix, paint)),
                    [sky(1.0)],
                    narrow(1.0e-6),
                );
                let expected = passed.map(|passed| {
                    let passed = f64::from(passed);
                    let (kept, tint) = if depth > 0.0 {
                        (passed.powf(THICKNESS / across / LENGTH), 1.0)
                    } else {
                        (1.0, passed)
                    };
                    let there_and_back = 1.0 - (reflected * kept).powi(2);
                    let entering = (tint * (1.0 - reflected)).powi(2);
                    reflected
                        + entering * kept / there_and_back
                        + entering * reflected * kept * kept / there_and_back
                });
                let options = Options {
                    color,
                    max_depth: 24,
                    samples: 16,
                    ..RGB
                };
                let pixels = world.trace(&context, options);
                let name = format!("{metres_per_unit}, {depth}, {passed:?}, {color}");
                assert_mean(
                    &name,
                    &pixels,
                    expected,
                    TOLERANCE + upsampling_error(color),
                );
            }
        }
    }

    #[derive(Clone, Copy)]
    struct Prism {
        ior: f32,
        dispersion: f32,
        face: [f64; 2],
    }

    impl Prism {
        fn passed(self, wavelength: f64) -> Option<([f64; 3], f64)> {
            let index = cauchy_index(self.ior.into(), self.dispersion.into(), wavelength);
            let [sine, cosine] = self.face;
            let inside = refracted([0.0, 0.0, 1.0], [sine, 0.0, cosine], index)?;
            let second = [-sine, 0.0, cosine];
            let outgoing = scaled(inside, -1.0);
            let leaving = refracted(outgoing, second, index.recip())?;
            let passed = (1.0 - Lobe::new(0.0, index).fresnel(cosine))
                * (1.0 - Lobe::new(0.0, index.recip()).fresnel(dot(outgoing, second)));
            Some((leaving, passed))
        }

        fn world(self, towards: [f64; 3], angle_degrees: f32) -> World {
            let [sine, cosine] = self.face;
            let glass = Surface {
                ior: self.ior,
                dispersion: self.dispersion,
                roughness: 0.0,
                ..GLASS
            };
            let x_axis = unit(cross([0.0, 1.0, 0.0], towards));
            let matrix = Affine3 {
                x_axis,
                y_axis: cross(towards, x_axis),
                z_axis: towards,
                translation: [0.0; 3],
            };
            let faces = [
                turned([sine, cosine], [0.0, 0.0, -4.0]),
                turned([sine, -cosine], [0.0, 0.0, -6.0]),
            ];
            World::new(
                faces.map(|matrix| (square(1.5), matrix, paint(glass))),
                [light(
                    LightShape::Distant { angle_degrees },
                    matrix,
                    WHITE,
                    1.0,
                )],
                narrow(1.0e-6),
            )
        }
    }

    #[test]
    fn gpu_prism_sends_each_wavelength_in_the_direction_of_the_law_of_snell() {
        let context = context();
        for (name, ior, dispersion, angle_degrees, tolerance) in [
            ("smooth", 1.03, 1.0, 0.4, 0.01),
            ("polished", 1.6, 0.2, 4.0, 0.02),
        ] {
            let prism = Prism {
                ior,
                dispersion,
                face: 0.4_f64.sin_cos().into(),
            };
            for aim in [440.0, 480.0, 530.0, 580.0, 630.0] {
                let (towards, _) = prism.passed(aim).unwrap();
                let largest_sine = f64::from(0.5 * angle_degrees).to_radians().sin();
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "the reference takes a spectrum in single precision"
                )]
                let spectrum = |wavelength: f64| {
                    let Some((leaving, passed)) = prism.passed(wavelength) else {
                        return 0.0;
                    };
                    let angle = cross(leaving, towards);
                    let is_lit = dot(angle, angle).sqrt() < largest_sine;
                    if is_lit { passed as f32 } else { 0.0 }
                };
                let expected = reference::rgb_under_daylight(spectrum, 8);
                let largest = expected.into_iter().fold(0.0, f64::max);
                let world = prism.world(towards, angle_degrees);
                for wavelengths in [1, 4, 8] {
                    let options = Options {
                        color: spectral(wavelengths),
                        max_depth: 2,
                        samples: 32,
                        seed: wavelengths,
                        ..RGB
                    };
                    let pixels = world.trace(&context, options);
                    for (axis, expected) in expected.into_iter().enumerate() {
                        let [mean, error] = mean_and_error(pixels.iter().map(|pixel| pixel[axis]));
                        let name = format!("{name}, {aim} nm, {wavelengths}");
                        println!("{name}: {mean} +- {error} for {expected}");
                        assert!(error < 0.02 * largest, "{name}: too much noise");
                        assert!(
                            (mean - expected).abs() <= 5.0 * error + tolerance * largest,
                            "{name}: {mean} +- {error} for {expected}"
                        );
                    }
                }
            }
        }
    }

    fn coloured(roughness: f32, dispersion: f32) -> Surface {
        Surface {
            roughness,
            dispersion,
            passed: [0.7, 0.4, 0.2],
            depth: 100.0,
            ..GLASS
        }
    }

    fn things_in_glass(glass: Surface) -> World {
        let ball = |radius| LightShape::Sphere { radius };
        let clay = Surface {
            base: [0.6, 0.5, 0.4],
            ..LAMBERT
        };
        World::new(
            [
                (outward_box(2.4), at([0.0, 0.0, -4.0]), paint(glass)),
                (outward_box(0.6), at([-0.4, -0.2, -4.2]), paint(clay)),
                (square(20.0), at([0.0, 0.0, -9.0]), paint(clay)),
            ],
            [
                light(ball(0.25), at([0.5, 0.35, -4.0]), LAMP, 20.0),
                light(ball(0.8), at([2.5, 2.0, -1.5]), WHITE, 5.0),
            ],
            narrow(0.9),
        )
    }

    #[test]
    fn gpu_techniques_agree_on_every_segment_inside_coloured_glass() {
        let context = context();
        for (transmission, roughness) in [(1.0, 0.45), (0.7, 0.6)] {
            let world = things_in_glass(Surface {
                transmission,
                ..coloured(roughness, 0.05)
            });
            for color in colors() {
                let trace = |techniques, seed, samples| {
                    let options = Options {
                        color,
                        max_depth: 6,
                        samples,
                        techniques,
                        seed,
                    };
                    world.trace(&context, options)
                };
                let both = trace(Techniques::Both, 0, 32);
                for (techniques, seed, samples) in
                    [(Techniques::Lights, 1, 64), (Techniques::Surfaces, 2, 64)]
                {
                    let alone = trace(techniques, seed, samples);
                    let name = format!("{transmission}, {roughness}, {color}, {techniques:?}");
                    assert_same_light(&name, &both, &alone, 0.02);
                }
            }
        }
    }

    #[test]
    fn gpu_techniques_agree_on_a_light_very_close_to_glass() {
        const DISTANCE: f64 = 1000.0;
        const GAP: f64 = 0.012;

        let context = context();
        let glass = Surface {
            roughness: 0.6,
            dispersion: 0.05,
            ..GLASS
        };
        let plane = [0.0, 0.0, -DISTANCE];
        for (place, radius, center) in [
            ("behind", 0.005, [0.0, 0.0, -DISTANCE - GAP]),
            ("across", 0.0115, [GAP, 0.0, -DISTANCE]),
        ] {
            let ball = LightShape::Sphere { radius };
            let world = World::new(
                [(square(50.0), at(plane), paint(glass))],
                [light(ball, at(center), WHITE, 1.0)],
                narrow(1.0e-6),
            );
            for color in colors() {
                let [both, lights, surfaces] = [
                    (Techniques::Both, 0),
                    (Techniques::Lights, 1),
                    (Techniques::Surfaces, 2),
                ]
                .map(|(techniques, seed)| {
                    let options = Options {
                        color,
                        samples: 64,
                        seed,
                        techniques,
                        ..RGB
                    };
                    world.trace(&context, options)
                });
                for (name, alone) in [("lights", lights), ("surfaces", surfaces)] {
                    let name = format!("{place}, {name}, {color}");
                    assert_same_light(&name, &both, &alone, 0.03);
                }
            }
        }
    }

    #[test]
    fn gpu_dispersive_glass_has_the_same_colour_for_every_number_of_wavelengths() {
        let context = context();
        for (name, glass) in [
            ("polished", coloured(0.0, 0.1)),
            ("rough", coloured(0.35, 0.1)),
            (
                "smooth",
                Surface {
                    ior: 1.025,
                    ..coloured(0.0, 0.1)
                },
            ),
        ] {
            let world = things_in_glass(glass);
            let trace = |wavelengths, samples| {
                let options = Options {
                    color: spectral(wavelengths),
                    max_depth: 6,
                    samples,
                    seed: wavelengths,
                    ..RGB
                };
                world.trace(&context, options)
            };
            let four = trace(4, 48);
            for (wavelengths, samples) in [(1, 96), (8, 48)] {
                let other = trace(wavelengths, samples);
                let name = format!("{name}, {wavelengths} wavelengths");
                assert_same_light(&name, &four, &other, 0.03);
            }
        }
    }

    #[test]
    fn gpu_glass_meets_other_surfaces_at_its_limits() {
        const TOLERANCE: f64 = 0.01;

        let context = context();
        let base = Surface {
            base: [0.7, 0.4, 0.2],
            passed: [1.0; 3],
            depth: 0.0,
            ..coloured(0.3, 0.0)
        };
        let nearly_opaque = [0.0, 1.0e-3].map(|transmission| Surface {
            transmission,
            ..base
        });
        let near_the_limit = [1.0304, 1.0306].map(|ior| Surface {
            ior,
            ..coloured(0.0, 0.0)
        });
        let faint = |ior, roughness| {
            [0.0, 1.0e-3].map(|dispersion| Surface {
                ior,
                ..coloured(roughness, dispersion)
            })
        };
        for (name, surfaces, color, most_noise) in [
            ("nearly opaque", nearly_opaque, ColorMode::Rgb, 1.0e-3),
            ("smooth and rough", near_the_limit, ColorMode::Rgb, 1.0e-3),
            (
                "smooth without dispersion",
                faint(1.02, 0.0),
                spectral(4),
                8.0e-3,
            ),
            (
                "rough without dispersion",
                faint(1.5, 0.3),
                spectral(4),
                1.0e-3,
            ),
        ] {
            let options = Options {
                color,
                max_depth: 6,
                samples: 64,
                ..RGB
            };
            let [first, second] =
                surfaces.map(|surface| things_in_glass(surface).trace(&context, options));
            for axis in 0..3 {
                let [mean, _] = mean_and_error(first.iter().map(|pixel| pixel[axis]));
                let pairs = first.iter().zip(&second);
                let [difference, error] =
                    mean_and_error(pairs.map(|(first, second)| first[axis] - second[axis]));
                println!("{name}: {mean}, {difference} +- {error}");
                assert!(error < most_noise * mean, "{name}: too much noise");
                assert!(
                    difference.abs() <= TOLERANCE * mean + 5.0 * error,
                    "{name}: {difference} +- {error} of {mean}"
                );
            }
        }
    }

    #[test]
    fn gpu_rgb_render_warns_about_dispersion_and_shows_the_glass_without_it() {
        let context = context();
        let [dispersive, plain] =
            [0.05, 0.0].map(|dispersion| things_in_glass(coloured(0.2, dispersion)));
        let of_target = |world: &World, target: &RenderTarget| {
            let render = Render::new(&context, &world.scene, target, &NodeLibrary::new());
            render.unwrap().warnings().to_vec()
        };
        let warnings =
            |world: &World, color| of_target(world, &world.target(Options { color, ..RGB }));
        let ignored = Warning::IgnoredDispersion { count: 1 };
        assert_eq!(
            warnings(&dispersive, ColorMode::Rgb),
            std::slice::from_ref(&ignored)
        );
        assert_eq!(warnings(&dispersive, spectral(4)), []);
        assert_eq!(warnings(&plain, ColorMode::Rgb), []);
        let mut debug = dispersive.target(RGB);
        debug.kernel = View::default().into();
        assert_eq!(of_target(&dispersive, &debug), []);

        let pane = || {
            let glass = paint(coloured(0.2, 0.05));
            (square(1.0), at([0.0, 0.0, -4.0]), glass)
        };
        let unlit = World::new([pane()], [], camera());
        assert_eq!(
            warnings(&unlit, ColorMode::Rgb),
            [Warning::NoLight, ignored.clone()]
        );
        let image = sky_image([2, 2], |_, _| grey(-1.0));
        let dome = dome(Some(image), Affine3::IDENTITY, WHITE);
        let below_zero = World::new([pane()], [dome], camera());
        assert_eq!(
            warnings(&below_zero, ColorMode::Rgb),
            [Warning::NegativeDomeValues { count: 12 }, ignored]
        );

        let options = Options {
            max_depth: 4,
            samples: 2,
            ..RGB
        };
        assert_eq!(
            dispersive.trace(&context, options),
            plain.trace(&context, options)
        );
    }

    #[test]
    fn gpu_open_plane_of_dark_glass_hides_the_sky_behind_it() {
        let context = context();
        let glass = Surface {
            roughness: 0.0,
            passed: [0.5; 3],
            depth: 100.0,
            ..GLASS
        };
        let plane: (Mesh, Affine3, Paint) = (square(50.0), at([0.0, 0.0, -2.0]), paint(glass));
        let world = World::new([plane], [sky(1.0)], narrow(1.0e-6));
        let options = Options {
            max_depth: 3,
            samples: 16,
            ..RGB
        };
        let pixels = world.trace(&context, options);
        assert_mean("open plane", &pixels, [0.04; 3], 1.0e-3);
    }
}
