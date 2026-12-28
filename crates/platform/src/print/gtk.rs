//! Optional native Linux dialog for desktops without a Print portal.
//! Resolve GTK 3 and its public dependencies together, only when needed.
use super::{PrintError, PrintOutcome, RenderedCrop, fit};
use libloading::Library;
use std::{
    ffi::{c_char, c_int, c_ulong, c_void},
    ptr::null_mut,
    sync::OnceLock,
};

type Ptr = *mut c_void;
type DrawPage = unsafe extern "C" fn(Ptr, Ptr, c_int, Ptr);
type Destroy = Option<unsafe extern "C" fn(Ptr, Ptr)>;

// Keep the DSO resident. GTK registers types and hooks that outlive one dialog.
macro_rules! bindings {
    ($($name:ident: fn($($arg:ty),*) $(-> $out:ty)?),* $(,)?) => {
        struct Gtk {
            _library: Library,
            $($name: unsafe extern "C" fn($($arg),*) $(-> $out)?,)*
        }
        impl Gtk {
            fn load() -> Result<Self, libloading::Error> {
                // SAFETY: Signatures below follow GTK 3, GObject, GdkPixbuf and
                // Cairo's C ABI. Symbols are retained beside their owning library.
                unsafe {
                    let library = Library::new("libgtk-3.so.0")?;
                    Ok(Self {
                        $($name: *library.get(concat!(stringify!($name), "\0").as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

bindings! {
    gtk_init_check: fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    gtk_print_operation_new: fn() -> Ptr,
    gtk_print_operation_set_n_pages: fn(Ptr, c_int),
    gtk_print_operation_set_job_name: fn(Ptr, *const c_char),
    gtk_print_operation_set_unit: fn(Ptr, c_int),
    gtk_print_operation_run: fn(Ptr, c_int, Ptr, *mut Ptr) -> c_int,
    gtk_print_operation_cancel: fn(Ptr),
    gtk_print_context_get_cairo_context: fn(Ptr) -> Ptr,
    gtk_print_context_get_width: fn(Ptr) -> f64,
    gtk_print_context_get_height: fn(Ptr) -> f64,
    g_signal_connect_data: fn(Ptr, *const c_char, DrawPage, Ptr, Destroy, c_int) -> c_ulong,
    g_signal_handler_disconnect: fn(Ptr, c_ulong),
    g_object_unref: fn(Ptr),
    gdk_pixbuf_new_from_data: fn(*const u8, c_int, c_int, c_int, c_int, c_int, c_int, Destroy, Ptr) -> Ptr,
    gdk_cairo_set_source_pixbuf: fn(Ptr, Ptr, f64, f64),
    cairo_save: fn(Ptr),
    cairo_translate: fn(Ptr, f64, f64),
    cairo_scale: fn(Ptr, f64, f64),
    cairo_paint: fn(Ptr),
    cairo_restore: fn(Ptr),
    cairo_status: fn(Ptr) -> c_int,
}

struct Job {
    gtk: &'static Gtk,
    image: Ptr,
    size: (u32, u32),
    failure: Option<PrintError>,
}

unsafe extern "C" fn draw_page(operation: Ptr, context: Ptr, _: c_int, data: Ptr) {
    // SAFETY: Connected only during a synchronous run. GTK lends us a live
    // print context on this thread. The crop and pixbuf outlive this callback.
    unsafe {
        let job = &mut *data.cast::<Job>();
        let api = job.gtk;
        let width = (api.gtk_print_context_get_width)(context);
        let height = (api.gtk_print_context_get_height)(context);
        let cr = (api.gtk_print_context_get_cairo_context)(context);
        match fit(job.size, width, height) {
            Ok(rect) if !cr.is_null() => {
                (api.cairo_save)(cr);
                (api.cairo_translate)(cr, rect.x, rect.y);
                (api.cairo_scale)(
                    cr,
                    rect.width / f64::from(job.size.0),
                    rect.height / f64::from(job.size.1),
                );
                (api.gdk_cairo_set_source_pixbuf)(cr, job.image, 0.0, 0.0);
                (api.cairo_paint)(cr);
                (api.cairo_restore)(cr);
                if (api.cairo_status)(cr) == 0 {
                    return;
                }
            }
            Err(error) => job.failure = Some(error),
            _ => {}
        }
        job.failure
            .get_or_insert_with(|| PrintError("Cannot draw the selection on the printer.".into()));
        (api.gtk_print_operation_cancel)(operation);
    }
}

pub(super) fn print(crop: &RenderedCrop) -> Result<PrintOutcome, PrintError> {
    const GTK_UNIT_POINTS: c_int = 1;
    const GTK_PRINT_OPERATION_ACTION_PRINT_DIALOG: c_int = 0;
    const GTK_PRINT_OPERATION_RESULT_APPLY: c_int = 1;
    const GTK_PRINT_OPERATION_RESULT_CANCEL: c_int = 2;
    static GTK: OnceLock<Result<Gtk, libloading::Error>> = OnceLock::new();
    let api = GTK.get_or_init(Gtk::load).as_ref().map_err(|error| {
        PrintError(format!(
            "No print portal or GTK 3 print dialog available. {error}"
        ))
    })?;
    let (w, h) = crop.pixels.dimensions();
    // SAFETY: The caller runs this dialog on the UI thread. The operation
    // defaults to synchronous rendering. Disconnect before freeing its data.
    unsafe {
        if (api.gtk_init_check)(null_mut(), null_mut()) == 0 {
            return Err(PrintError(
                "Cannot open a GTK print dialog on this display.".into(),
            ));
        }
        let image = (api.gdk_pixbuf_new_from_data)(
            crop.pixels.as_ptr(),
            0,
            1,
            8,
            w as i32,
            h as i32,
            (w * 4) as i32,
            None,
            null_mut(),
        );
        if image.is_null() {
            return Err(PrintError("Cannot load the selection for printing.".into()));
        }
        let op = (api.gtk_print_operation_new)();
        if op.is_null() {
            (api.g_object_unref)(image);
            return Err(PrintError("Cannot start GTK printing.".into()));
        }
        (api.gtk_print_operation_set_n_pages)(op, 1);
        (api.gtk_print_operation_set_unit)(op, GTK_UNIT_POINTS);
        (api.gtk_print_operation_set_job_name)(op, c"MangoSnip".as_ptr());
        let mut job = Job {
            gtk: api,
            image,
            size: (w, h),
            failure: None,
        };
        let signal = (api.g_signal_connect_data)(
            op,
            c"draw-page".as_ptr(),
            draw_page,
            (&raw mut job).cast(),
            None,
            0,
        );
        let status = if signal != 0 {
            let result = (api.gtk_print_operation_run)(
                op,
                GTK_PRINT_OPERATION_ACTION_PRINT_DIALOG,
                null_mut(),
                null_mut(),
            );
            (api.g_signal_handler_disconnect)(op, signal);
            result
        } else {
            0
        };
        (api.g_object_unref)(op);
        (api.g_object_unref)(image);
        match (job.failure, status) {
            (Some(error), _) => Err(error),
            (None, GTK_PRINT_OPERATION_RESULT_APPLY) => Ok(PrintOutcome::Printed),
            (None, GTK_PRINT_OPERATION_RESULT_CANCEL) => Ok(PrintOutcome::Cancelled),
            _ => Err(PrintError(
                "GTK could not print. Check the selected printer.".into(),
            )),
        }
    }
}
