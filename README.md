CDI Writer  
=========
  
A utility to create DiscJuggler CDI disc image files from raw binary or .wav audio files. This is useful when building Atari Jaguar CD projects and testing them on the  [RetroHQ Jaguar GameDrive](https://www.retrohq.co.uk/products/atari-jaguar-gd-flash-cartridge) or in [Rich Whitehouse's BigPEmu](https://www.richwhitehouse.com/jaguar/) before burning them to an actual disc for testing on real Jaguar CD hardware. This in turn cuts down a lot on the number of discs you need to toss in the bin when  
testing Cinepak content.  
  
Usage
--------
To create a .cdi image from a list of raw binary or WAV files, just specify the list of files you'd like to include in the image, and specify the output file name with the -o <output_file.cdi> parameter. Multi-session discs can be created by inserting the --session parameter as a separator. WAV files are identified by their extension. All other files are treated as raw binary data. Examples:

1. Create a single-session disc from a set of WAV files:
   ```bash
   $ cdi-writer -o mydisc.cdi track1.wav track2.wav track3.wav
   ```
 2. Create a single-session disc with raw binary and wav files
    ```bash
    $ cdi-writer -o mydisc.cdi track1.raw track2.wav track3.bin
    ```
 3. Create a multi-session disc with raw binary and wav files
     ```bash
     $ cdi-writer -o mydisc.cdi warning.wav --session cpkdemo.raw track1.t01 track2.t02 trk_03b.raw
     ```

Note the 3rd example is what you would use to generate a well-formed Jaguar Cinepak disc after creating the appropriate track files for it. This should play on BigPEmu with the BIOS images unset (this bypasses encryption).

Status
--------
This is beta software. I haven't yet tested the images on an actual Jaguar CD by burning it to a disc. I have verified it generates a DiscJuggler image file that is functionally identical to that produced by ripping a working Jaguar CD when given the same inputs I previously passed to cdrecord when burning the real CD.

    






