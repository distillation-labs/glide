// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Glide",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .library(name: "GlideCore", targets: ["GlideCore"]),
        .library(name: "GlideCloud", targets: ["GlideCloud"]),
        .library(name: "GlideAX", targets: ["GlideAX"]),
        .library(name: "GlideOverlay", targets: ["GlideOverlay"]),
        .library(name: "GlideTap", targets: ["GlideTap"]),
        .executable(name: "GlideProbe", targets: ["GlideProbe"]),
        .executable(name: "GlideApp", targets: ["GlideApp"]),
    ],
    targets: [
        .target(
            name: "GlideCore",
            exclude: ["README.md"],
            resources: [
                .process("Resources"),
            ]
        ),
        .target(
            name: "GlideCloud",
            dependencies: ["GlideCore"],
            exclude: ["README.md"]
        ),
        .target(
            name: "GlideAX",
            dependencies: ["GlideCore"],
            exclude: ["README.md"]
        ),
        .target(
            name: "GlideOverlay",
            dependencies: ["GlideCore"],
            exclude: ["README.md"]
        ),
        .target(
            name: "GlideTap",
            dependencies: ["GlideCore"],
            exclude: ["README.md"]
        ),
        .executableTarget(
            name: "GlideProbe",
            dependencies: ["GlideCore", "GlideAX", "GlideTap"],
            exclude: ["README.md"]
        ),
        .executableTarget(
            name: "GlideApp",
            dependencies: ["GlideCore", "GlideCloud", "GlideAX", "GlideOverlay", "GlideTap"]
        ),
        .testTarget(
            name: "GlideCoreTests",
            dependencies: ["GlideCore"]
        ),
        .testTarget(
            name: "GlideCloudTests",
            dependencies: ["GlideCloud", "GlideCore"]
        ),
        .testTarget(
            name: "GlideAppTests",
            dependencies: ["GlideApp", "GlideCore"]
        ),
    ]
)
